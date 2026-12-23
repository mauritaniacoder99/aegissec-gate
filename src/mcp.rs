use crate::{Action, Gate, Profile, Receiver, Result};
use serde::Deserialize;
use serde_json::{Value, json, value::RawValue};
use std::{
    io::{BufRead, Read, Write},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

pub const VERSION: &str = "2025-11-25";
pub const FRAME: usize = 8192;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Message<'a> {
    jsonrpc: &'a str,
    #[serde(borrow)]
    id: Option<&'a RawValue>,
    method: &'a str,
    #[serde(borrow)]
    params: Option<&'a RawValue>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Initialize {
    protocol_version: String,
    #[serde(rename = "clientInfo")]
    _client: Value,
    #[serde(rename = "capabilities")]
    _capabilities: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolCall {
    name: String,
    arguments: Arguments,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    operation_id: String,
}

fn error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn tools() -> Value {
    let entries: Vec<_> = [("read","Read a public placeholder"),("restricted","Read a restricted placeholder"),
        ("note","Record an internal note marker"),("publish","Record a reviewed public marker")]
        .into_iter().map(|(name, description)| json!({
            "name":name, "description":description,
            "inputSchema":{"type":"object","additionalProperties":false,"required":["operation_id"],
                "properties":{"operation_id":{"type":"string","maxLength":48,"pattern":"^[a-zA-Z0-9_-]+$"}}}
        })).collect();
    json!({"tools":entries})
}

#[derive(Default)]
pub struct Session {
    lifecycle: u8,
}

impl Session {
    pub fn handle<R: Receiver>(
        &mut self,
        line: &[u8],
        gate: &Mutex<Gate<R>>,
        binding: Profile,
        now: Option<u64>,
    ) -> Option<Value> {
        let Ok(message) = serde_json::from_slice::<Message<'_>>(line) else {
            return Some(error(Value::Null, -32700, "Invalid message"));
        };
        let id = message
            .id
            .and_then(|raw| serde_json::from_str::<Value>(raw.get()).ok());
        if message.jsonrpc != "2.0"
            || id.as_ref().is_some_and(|v| {
                !(v.is_i64() || v.is_u64() || v.as_str().is_some_and(|value| value.len() <= 128))
            })
        {
            return Some(error(Value::Null, -32600, "Invalid request"));
        }
        let Some(id) = id else {
            if message.method == "notifications/initialized" && self.lifecycle == 1 {
                self.lifecycle = 2;
            }
            return None;
        };
        let result = match message.method {
            "ping" => json!({}),
            "initialize" if self.lifecycle == 0 => {
                let params = message
                    .params
                    .and_then(|raw| serde_json::from_str::<Initialize>(raw.get()).ok());
                if params.is_none_or(|p| p.protocol_version.is_empty()) {
                    return Some(error(id, -32602, "Invalid initialization"));
                }
                self.lifecycle = 1;
                json!({"protocolVersion":VERSION, "serverInfo":{"name":"aegissec-gate","version":"0.1.0"},
                    "capabilities":{"tools":{"listChanged":false}}})
            }
            _ if self.lifecycle != 2 => return Some(error(id, -32002, "Initialize first")),
            "tools/list" => tools(),
            "tools/call" => {
                let Some(call) = message
                    .params
                    .and_then(|raw| serde_json::from_str::<ToolCall>(raw.get()).ok())
                else {
                    return Some(error(id, -32602, "Invalid tool arguments"));
                };
                let action = Action::parse(&call.name);
                let mut gate = match gate.lock() {
                    Ok(gate) => gate,
                    Err(_) => return Some(error(id, -32000, "Gate unavailable")),
                };
                match gate.invoke(binding, &call.arguments.operation_id, action, now) {
                    Ok(outcome) => {
                        let mut summary = json!({"reference":outcome.review_reference.unwrap_or(outcome.event.sequence),
                            "verdict":outcome.event.verdict,"reason":outcome.event.reason,
                            "phase":outcome.event.phase,"duplicate":outcome.duplicate});
                        if !outcome.duplicate
                            && matches!(
                                outcome.event.phase,
                                crate::Phase::Received | crate::Phase::EffectConfirmed
                            )
                            && let Some(Action::Read | Action::Restricted) = action
                        {
                            summary["placeholder"] = json!("synthetic-placeholder");
                        }
                        json!({"content":[{"type":"text","text":summary.to_string()}],
                            "structuredContent":summary, "isError":outcome.event.verdict != crate::Verdict::Admit})
                    }
                    Err(_) => {
                        return Some(error(id, -32000, "Gate unavailable; audit gap possible"));
                    }
                }
            }
            _ => return Some(error(id, -32601, "Method not found")),
        };
        Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
    }
}

pub fn now() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|t| t.as_secs())
}

pub fn serve<R: Receiver>(
    mut input: impl BufRead,
    mut output: impl Write,
    gate: &Mutex<Gate<R>>,
    binding: Profile,
) -> Result<()> {
    let mut session = Session::default();
    loop {
        let mut line = Vec::new();
        let count = (&mut input)
            .take(FRAME as u64 + 1)
            .read_until(b'\n', &mut line)?;
        if count == 0 {
            return Ok(());
        }
        if count > FRAME || line.last() != Some(&b'\n') {
            return Err("stdio frame limit or truncated frame".into());
        }
        if let Some(response) = session.handle(&line, gate, binding, now()) {
            let bytes = serde_json::to_vec(&response)?;
            output.write_all(&bytes)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
}
