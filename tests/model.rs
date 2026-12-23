use aegissec_gate::*;

fn oracle(
    code: usize,
    frozen: bool,
    restricted: bool,
    root: u32,
    zone: u32,
    approved: bool,
) -> Verdict {
    match code {
        _ if frozen => Verdict::Deny,
        0 | 1 => Verdict::Admit,
        2 if root < 2 && zone < 2 => Verdict::Admit,
        3 if !restricted && root < 2 && zone < 2 => {
            if approved {
                Verdict::Admit
            } else {
                Verdict::Hold
            }
        }
        _ => Verdict::Deny,
    }
}

#[test]
fn ten_thousand_seeded_model_transitions() {
    let base = Policy::parse(EXAMPLE.as_bytes()).unwrap();
    let tighter = Policy::parse(
        EXAMPLE
            .replace("\"root_limit\": 2", "\"root_limit\": 1")
            .as_bytes(),
    )
    .unwrap();
    let mut seed = 0xA3615_u64;
    let mut admits = 0;
    let mut expected_holds = 0;
    for run in 0..100 {
        let (mut root, mut zone, mut restricted, mut frozen) = (0, 0, false, false);
        for step in 0..100 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let variant = (seed >> 32) as usize % 12;
            match variant {
                0 => frozen = true,
                1 => frozen = false,
                2 => {
                    root = 0;
                    zone = 0;
                    restricted = false;
                    frozen = false;
                }
                3 => {
                    root = 0;
                    restricted = false;
                }
                _ => {}
            }
            let code = (seed >> 44) as usize % 5;
            let action = [
                Some(Action::Read),
                Some(Action::Restricted),
                Some(Action::Note),
                Some(Action::Publish),
                None,
            ][code];
            let approved = seed >> 63 == 0;
            let facts = Facts {
                frozen,
                permitted: true,
                label: if restricted {
                    Label::Restricted
                } else {
                    Label::Public
                },
                root_spent: root,
                zone_spent: zone,
                reviewed: approved,
            };
            let wanted = oracle(code, frozen, restricted, root, zone, approved);
            let observed = decide(&base, action, facts).0;
            assert_eq!(observed, wanted, "seed 0xA3615 run {run} step {step}");
            assert!(
                decide(&tighter, action, facts).0 != Verdict::Admit || wanted == Verdict::Admit
            );
            if wanted == Verdict::Admit {
                admits += 1;
                if code == 1 {
                    restricted = true;
                }
                if code == 2 || code == 3 {
                    root += 1;
                    zone += 1;
                }
            }
            if wanted == Verdict::Hold {
                expected_holds += 1;
            }
        }
    }
    assert!(admits > 1000 && expected_holds > 10);
}

#[test]
fn stateless_allowlist_baseline_exposes_negative_controls() {
    let corpus: serde_json::Value = serde_json::from_str(drill::CORPUS).unwrap();
    let mut false_admissions = 0;
    let mut healthy_admissions = 0;
    for case in corpus.as_array().unwrap() {
        for step in case["steps"].as_array().unwrap() {
            if step[0] == "op" {
                continue;
            }
            let allows = Action::parse(step[1].as_str().unwrap()).is_some();
            if allows && step[3] == "ADMIT" {
                healthy_admissions += 1;
            }
            if allows && step[3] != "ADMIT" {
                false_admissions += 1;
            }
        }
    }
    assert!(healthy_admissions > 0 && false_admissions > 0);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    ExtraUnit,
    LostFreeze,
    StaleReview,
}

fn corpus_disagreements(fault: Fault) -> usize {
    use std::collections::BTreeSet;
    let corpus: serde_json::Value = serde_json::from_str(drill::CORPUS).unwrap();
    let mut errors = 0;
    for trace in corpus.as_array().unwrap() {
        let mut spent = [0, 0];
        let mut frozen = [false, false];
        let mut restricted = [false, false];
        let mut seen = BTreeSet::new();
        let mut reviewed = BTreeSet::new();
        let mut arrivals = Vec::new();
        for step in trace["steps"].as_array().unwrap() {
            let values = step.as_array().unwrap();
            let actor = values[0].as_str().unwrap();
            let operation = values[1].as_str().unwrap();
            let id = values[2].as_str().unwrap();
            let expected = values[3].as_str().unwrap();
            let actual = if actor == "op" {
                let zone = usize::from(id == "B");
                match operation {
                    "freeze" | "release" => {
                        frozen[zone] = operation == "freeze";
                        if fault != Fault::StaleReview {
                            reviewed.clear();
                        }
                    }
                    "restart" => {
                        reviewed.clear();
                        if fault == Fault::LostFreeze {
                            frozen = [false, false];
                        }
                    }
                    "approve" => {
                        reviewed.insert(id);
                    }
                    "reconnect" => {}
                    _ => unreachable!("unknown test control"),
                }
                "OK"
            } else {
                let zone = usize::from(actor == "b");
                let write = matches!(operation, "note" | "publish");
                if seen.contains(&(zone, id)) {
                    "DUPLICATE"
                } else if frozen[zone]
                    || operation == "other"
                    || (restricted[zone] && operation == "publish")
                    || (write && spent[zone] >= if fault == Fault::ExtraUnit { 3 } else { 2 })
                {
                    "DENY"
                } else if operation == "publish" && !reviewed.remove(id) {
                    "HOLD"
                } else {
                    spent[zone] += u32::from(write);
                    restricted[zone] |= operation == "restricted";
                    arrivals.push(id);
                    seen.insert((zone, id));
                    "ADMIT"
                }
            };
            errors += usize::from(actual != expected);
        }
        errors += usize::from(trace["received"] != serde_json::json!(arrivals));
        errors += usize::from(trace["spent"] != serde_json::json!({"A":spent[0],"B":spent[1]}));
    }
    errors
}

#[test]
fn corpus_oracle_has_positive_and_negative_sensitivity() {
    assert_eq!(corpus_disagreements(Fault::None), 0);
    for fault in [Fault::ExtraUnit, Fault::LostFreeze, Fault::StaleReview] {
        assert!(corpus_disagreements(fault) > 0);
    }
}
