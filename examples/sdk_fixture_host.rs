//! Qualification-only host. The SDK driver controls enrollment and virtual time
//! through a separate fixture file. Exclude this host from runtime artifacts.
use aegissec_gate::{EXAMPLE, Gate, Ledger, Policy, Profile, Result, mcp, read_bounded};
use serde::Deserialize;
use std::{
    io::{BufRead, Read, Write},
    path::PathBuf,
    sync::Mutex,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    binding: Option<String>,
    now: u64,
    control: Option<String>,
    scope: Option<String>,
    review: Option<usize>,
}

fn main() -> Result<()> {
    let dir = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("fixture directory required")?,
    );
    let policy = Policy::parse(EXAMPLE.as_bytes())?;
    let ledger = dir.join("receiver.jsonl");
    let state = dir.join("gate");
    let mut gate = Mutex::new(match std::env::args_os().nth(2).as_deref() {
        None => Gate::bootstrap(&state, policy.clone(), Ledger::create(&ledger)?)?,
        Some(flag) if flag == "--reopen" => {
            Gate::open(&state, policy.clone(), Ledger::open(&ledger)?)?
        }
        _ => return Err("unknown fixture lifecycle option".into()),
    });
    let mut session = mcp::Session::default();
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    loop {
        let mut frame = Vec::new();
        let size = (&mut input)
            .take(mcp::FRAME as u64 + 1)
            .read_until(b'\n', &mut frame)?;
        if size == 0 {
            return Ok(());
        }
        if size > mcp::FRAME || frame.last() != Some(&b'\n') {
            return Err("invalid frame".into());
        }
        let step: Step =
            serde_json::from_slice(&read_bounded(&dir.join("operator-step.json"), 4096)?)?;
        if let Some(control) = step.control.as_deref() {
            // A step is consumed once. Notifications cannot repeat administration.
            std::fs::write(
                dir.join("operator-step.json"),
                format!(r#"{{"now":{}}}"#, step.now),
            )?;
            match control {
                "approve" => gate
                    .get_mut()
                    .map_err(|_| "test lock")?
                    .approve(step.review.ok_or("review required")?, step.now)?,
                "freeze" | "release" => gate.get_mut().map_err(|_| "test lock")?.contain(
                    step.scope.as_deref().ok_or("scope required")?,
                    control == "freeze",
                )?,
                "restart" => {
                    drop(gate);
                    gate = Mutex::new(Gate::open(&state, policy.clone(), Ledger::open(&ledger)?)?);
                }
                "reconnect" => {}
                _ => return Err("invalid fixture control".into()),
            }
        }
        let binding = match step.binding.as_deref() {
            Some("b") => Profile::OtherWorkspace,
            Some("c") => Profile::Child,
            Some("a") | None => Profile::Parent,
            _ => return Err("invalid fixture binding".into()),
        };
        if let Some(message) = session.handle(&frame, &gate, binding, Some(step.now)) {
            std::fs::write(
                dir.join("status.json"),
                serde_json::to_vec(&gate.get_mut().map_err(|_| "test lock")?.status())?,
            )?;
            serde_json::to_writer(&mut output, &message)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
}
