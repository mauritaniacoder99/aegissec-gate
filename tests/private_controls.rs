use aegissec_gate::controls;
use std::fs;

#[test]
fn private_summary_has_no_authority_and_outputs_no_canaries() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("private queue");
    let file = temp.path().join("invented.control.json");
    let input = r#"{"schema":1,"lesson":"PRIVATE-LESSON-CANARY","visibility":"private","category":"data_flow","invariant":"ROOT_LABEL_LIMIT","fixture":"restricted_then_public","expected":"DENY","reviewer":"PRIVATE-REVIEWER-CANARY","revision":1}"#;
    fs::write(&file, input).unwrap();
    controls::command("init", &dir, &[]).unwrap();
    let import = || controls::command("import", &dir, &[file.to_str().unwrap()]).unwrap();
    let pending = import();
    let digest = pending["digest"].as_str().unwrap();
    assert_eq!(pending["status"], "pending");
    assert!(!pending.to_string().contains("CANARY"));
    assert_eq!(import()["status"], "duplicate");
    assert_eq!(
        controls::command("test", &dir, &[]).unwrap()["passed_pairs"],
        0
    );
    controls::command("approve", &dir, &[digest]).unwrap();
    assert_eq!(
        controls::command("test", &dir, &[]).unwrap()["passed_pairs"],
        1
    );
    fs::write(&file, input.replace("REVIEWER-CANARY", "ALTERNATE-CANARY")).unwrap();
    let conflict = import();
    assert_eq!(conflict["status"], "conflict");
    assert!(controls::command("approve", &dir, &[conflict["digest"].as_str().unwrap()]).is_err());
    fs::write(&file, input.replace("\"revision\":1", "\"revision\":2")).unwrap();
    let revised = import();
    let revised = revised["digest"].as_str().unwrap();
    controls::command("approve", &dir, &[revised]).unwrap();
    assert!(controls::command("deactivate", &dir, &[digest]).is_err());
    controls::command("deactivate", &dir, &[revised]).unwrap();
    assert_eq!(
        controls::command("test", &dir, &[]).unwrap()["passed_pairs"],
        0
    );
    assert!(temp.path().join("private queue/queue.json").is_file());
}
