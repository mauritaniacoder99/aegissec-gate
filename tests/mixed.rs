use aegissec_gate::*;
use serde_json::{Value, json};
use std::sync::Mutex;

#[test]
fn mcp_child_and_host_parent_share_classification_quota_and_freeze() {
    let tmp = tempfile::tempdir().unwrap();
    let ledger = tmp.path().join("receiver.jsonl");
    let gate = Mutex::new(
        Gate::bootstrap(
            &tmp.path().join("gate"),
            Policy::parse(EXAMPLE.as_bytes()).unwrap(),
            Ledger::create(&ledger).unwrap(),
        )
        .unwrap(),
    );
    let mut session = mcp::Session::default();
    let mut send =
        |msg: Value| session.handle(msg.to_string().as_bytes(), &gate, Profile::Child, Some(1));
    let call = |id: u64, name: &str, op: &str| {
        json!({"jsonrpc":"2.0","id":id,"method":"tools/call",
        "params":{"name":name,"arguments":{"operation_id":op}}})
    };
    assert!(
        send(call(1, "read", "early"))
            .unwrap()
            .get("error")
            .is_some()
    );
    assert_eq!(
        send(
            json!({"jsonrpc":"2.0","id":2,"method":"initialize","params":{
        "protocolVersion":"2025-11-25","clientInfo":{},"capabilities":{}}})
        )
        .unwrap()["result"]["protocolVersion"],
        mcp::VERSION
    );
    assert!(send(json!({"jsonrpc":"2.0","method":"notifications/initialized"})).is_none());
    gate.lock()
        .unwrap()
        .invoke(Profile::Parent, "r", Some(Action::Restricted), Some(1))
        .unwrap();
    assert_eq!(
        send(call(3, "publish", "p")).unwrap()["result"]["structuredContent"]["reason"],
        "LABEL_LIMIT"
    );
    assert_eq!(
        send(call(4, "note", "n")).unwrap()["result"]["structuredContent"]["verdict"],
        "ADMIT"
    );
    gate.lock()
        .unwrap()
        .invoke(Profile::Parent, "n2", Some(Action::Note), Some(1))
        .unwrap();
    assert_eq!(
        send(call(5, "note", "n3")).unwrap()["result"]["structuredContent"]["reason"],
        "QUOTA"
    );
    gate.lock().unwrap().contain("A", true).unwrap();
    assert_eq!(
        send(call(6, "read", "r2")).unwrap()["result"]["structuredContent"]["reason"],
        "FREEZE_ACTIVE"
    );
    gate.lock()
        .unwrap()
        .invoke(Profile::OtherWorkspace, "b", Some(Action::Note), Some(1))
        .unwrap();
    let arrivals = drill::arrivals(&ledger).unwrap();
    assert_eq!(
        arrivals
            .iter()
            .map(|item| item.operation.as_str())
            .collect::<Vec<_>>(),
        ["r", "n", "n2", "b"]
    );
}
