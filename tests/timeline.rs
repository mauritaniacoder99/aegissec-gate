use aegissec_gate::{drill, timeline};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn records(path: &Path) -> Vec<Value> {
    fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}
fn overwrite(path: &Path, records: &[Value]) {
    fs::write(
        path,
        records
            .iter()
            .map(|row| format!("{row}\n"))
            .collect::<String>(),
    )
    .unwrap();
}
fn new_drill() -> (tempfile::TempDir, std::path::PathBuf, Value) {
    let temp = tempfile::tempdir().unwrap();
    let run = temp.path().join("fresh drill");
    let result = drill::run(&run).unwrap();
    fs::write(run.join("summary.json"), result.to_string()).unwrap();
    (temp, run, result)
}

#[test]
fn logical_steps_freeze_boundaries_and_case_local_references() {
    let (_temp, run, result) = new_drill();
    let cases = result["cases"].as_array().unwrap();
    let mut totals = [0; 5];
    for case in cases {
        let (audit, problem) =
            timeline::verify_directory(&run.join(case["case"].as_str().unwrap())).unwrap();
        assert!(!problem, "{audit}");
        for (total, key) in totals.iter_mut().zip([
            "observations",
            "policy_decisions",
            "operator_results",
            "duplicates",
            "arrivals",
        ]) {
            *total += audit["timeline"]
                .get(key)
                .unwrap_or(&audit[key])
                .as_u64()
                .unwrap();
        }
    }
    assert_eq!(totals, [39, 24, 14, 1, 13]);
    let frozen = run.join("freeze_survives_restart");
    let audit = timeline::verify_directory(&frozen).unwrap().0;
    assert_eq!(audit["timeline"]["cross_scope_arrivals"], json!([4]));
    assert_eq!(audit["timeline"]["frozen_scope_handoffs"], json!([]));
    let journal = records(&frozen.join(timeline::FILE));
    assert_eq!(journal[6]["outcome"]["verdict"], "DENY");
    assert_eq!(journal[10]["outcome"]["method"], "store_reopen");
    assert_eq!(journal[10]["outcome"]["after"]["generation"], 1);
    assert_eq!(journal[12]["outcome"]["verdict"], "DENY");
    let first = timeline::verify_directory(&run.join("restricted_then_public"))
        .unwrap()
        .0;
    assert_eq!(first["timeline"]["run"], audit["timeline"]["run"]);
    assert_ne!(first["timeline"]["case"], audit["timeline"]["case"]);
    let args = run.join("old_review_invalid");
    let rows = records(&args.join(timeline::FILE));
    assert_eq!(rows[6]["outcome"]["before"]["reviews"], json!([1]));
    assert_eq!(rows[6]["outcome"]["after"]["reviews"], json!([]));
    assert_eq!(rows[12]["outcome"]["review"], 2);
    assert_eq!(rows[16]["outcome"]["original_step"], 7);
    assert_eq!(
        timeline::verify_directory(&args).unwrap().0["timeline"]["spent"],
        json!({"A":1,"B":0})
    );
}

#[test]
fn shared_timestamps_and_missing_observations_are_independent_of_ledger() {
    let (_temp, run, _) = new_drill();
    let case = run.join("old_review_invalid");
    let path = case.join(timeline::FILE);
    let mut rows = records(&path);
    for row in &mut rows {
        if row["record"] == "attempt" {
            row["time"] = json!(1);
        }
    }
    let containment = case.join("containment.jsonl");
    let mut boundaries = records(&containment);
    for boundary in &mut boundaries {
        boundary["trusted_time"] = json!(1);
    }
    overwrite(&containment, &boundaries);
    overwrite(&path, &rows);
    assert!(!timeline::verify_directory(&case).unwrap().1);
    let prior = fs::read(case.join("receiver.jsonl")).unwrap();
    rows.retain(|row| !(row["record"] == "observed" && row["step"] == 6));
    overwrite(&path, &rows);
    let (audit, problem) = timeline::verify_directory(&case).unwrap();
    assert!(problem);
    assert_eq!(audit["timeline"]["coverage"], "incomplete");
    assert_eq!(audit["timeline"]["missing_observations"], json!([6]));
    assert_eq!(audit["arrivals"], 1);
    assert_eq!(prior, fs::read(case.join("receiver.jsonl")).unwrap());
}

#[test]
fn interrupted_reopen_and_duplicate_receiver_cannot_qualify() {
    let (_temp, run, _) = new_drill();
    let case = run.join("freeze_survives_restart");
    let journal = case.join(timeline::FILE);
    let rows = records(&journal);
    overwrite(&journal, &rows[..10]);
    let (audit, problem) = timeline::verify_directory(&case).unwrap();
    assert!(problem);
    assert_eq!(
        audit["timeline"]["missing_observations"],
        json!([5, 6, 7, 8])
    );
    overwrite(&journal, &rows);
    let ledger = case.join("receiver.jsonl");
    let mut received = records(&ledger);
    received.push(received.last().unwrap().clone());
    overwrite(&ledger, &received);
    let (audit, problem) = timeline::verify_directory(&case).unwrap();
    assert!(problem);
    assert_eq!(audit["inconsistent"].as_array().unwrap().len(), 1);
    assert_eq!(audit["matched_unique_arrivals"], 3);
    fs::remove_file(&journal).unwrap();
    assert_eq!(
        timeline::verify_directory(&case).unwrap().0["timeline"]["coverage"],
        "incomplete"
    );
}

#[test]
fn legacy_export_report_retains_arrival_count_and_english_fallback() {
    let (temp, run, mut result) = new_drill();
    result.as_object_mut().unwrap().remove("evidence_schema");
    let name = "old_review_invalid";
    result["cases"]
        .as_array_mut()
        .unwrap()
        .retain(|case| case["case"] == name);
    let case = run.join(name);
    fs::remove_file(case.join(timeline::FILE)).unwrap();
    fs::remove_file(case.join("containment.jsonl")).unwrap();
    fs::write(run.join("summary.json"), result.to_string()).unwrap();
    let target = temp.path().join("legacy report");
    drill::render_export(&run, &target).unwrap();
    let html = fs::read_to_string(target.join("report.html")).unwrap();
    assert!(html.contains(r#"<html lang="en" dir="ltr">"#));
    assert!(html.contains("Complete logical-step coverage is unavailable"));
    assert!(html.contains("Receiver ledger records 1"));
    let output = Command::new(env!("CARGO_BIN_EXE_aegissec-gate"))
        .args(["evidence", "verify"])
        .arg(case)
        .output()
        .unwrap();
    assert!(output.status.success());
    let audit: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(audit["timeline"]["coverage"], "legacy_incomplete");
    assert_eq!(audit["authenticated"], false);
}

#[test]
fn fresh_offline_report_uses_explicit_english_states_and_accessible_details() {
    let (_temp, run, result) = new_drill();
    drill::html(&run, &result).unwrap();
    let html = fs::read_to_string(run.join("report.html")).unwrap();
    for expected in [
        r#"<html lang="en" dir="ltr">"#,
        "Unsigned evidence",
        "Positive control",
        "Store reopened in the same process",
        "Logical reconnect simulated",
        "Original admission",
        "external effect unconfirmed",
        r#"aria-label="Timeline legend""#,
        "<summary>Evidence details",
    ] {
        assert!(html.contains(expected), "{expected}");
    }
    assert_eq!(html.matches("<article").count(), 39);
    assert!(!html.contains("<script"));
}

#[test]
fn stale_run_identity_prevents_a_verified_freeze_overview() {
    let (temp, run, mut summary) = new_drill();
    summary["run"] = json!("different-run");
    fs::write(run.join("summary.json"), summary.to_string()).unwrap();
    let target = temp.path().join("stale");
    drill::render_export(&run, &target).unwrap();
    let html = fs::read_to_string(target.join("report.html")).unwrap();
    assert!(html.contains("unverified run or case identity"));
    assert!(!html.contains("Positive control: receiver arrival"));
    assert!(!html.contains("Scope A freeze timeline"));
}

#[test]
fn started_work_and_a_missing_freeze_acknowledgement_remain_distinct() {
    let (temp, run, summary) = new_drill();
    drill::html(&run, &summary).unwrap();
    let html = fs::read_to_string(run.join("report.html")).unwrap();
    assert!(html.contains("Previously started operations in scope: r1"));
    let path = run.join("freeze_survives_restart").join(timeline::FILE);
    let mut rows = records(&path);
    rows.retain(|row| !(row["record"] == "observed" && row["step"] == 2));
    overwrite(&path, &rows);
    let target = temp.path().join("missing acknowledgement");
    drill::render_export(&run, &target).unwrap();
    let html = fs::read_to_string(target.join("report.html")).unwrap();
    assert!(html.contains("first missing observation at step 2"));
    assert!(!html.contains("Scope A freeze timeline"));
    assert!(!html.contains("Positive control: receiver arrival"));
}
