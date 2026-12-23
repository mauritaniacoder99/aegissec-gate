//! The synthetic driver's journal. Verification uses only exported records.
use crate::{Action, Arrival, Event, Phase, Reason, Result, Verdict, drill, read_bounded};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Write,
    path::Path,
};

pub const FILE: &str = "timeline.jsonl";

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "record", rename_all = "snake_case", deny_unknown_fields)]
pub enum Record {
    Begin {
        schema: u32,
        run: String,
        case: String,
        planned_steps: usize,
        authenticated: bool,
    },
    Attempt {
        step: usize,
        time: u64,
        actor: String,
        operation: String,
        reference: String,
        scope: String,
        expected: String,
    },
    Observed {
        step: usize,
        outcome: Observation,
    },
    Finish {
        steps: usize,
        spent: BTreeMap<String, u32>,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum Observation {
    Guard {
        sequence: usize,
        verdict: Verdict,
        review: Option<usize>,
    },
    OriginalReceipt {
        original_step: usize,
        sequence: usize,
    },
    OperatorResult {
        method: Control,
        change: Option<usize>,
        review: Option<usize>,
        before: Box<Snapshot>,
        after: Box<Snapshot>,
    },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    Approve,
    FreezeBarrier,
    ReleaseBarrier,
    StoreReopen,
    LogicalReconnect,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub generation: u64,
    pub frozen: BTreeMap<String, bool>,
    pub spent: BTreeMap<String, u32>,
    pub labels: BTreeMap<String, crate::Label>,
    pub reviews: BTreeSet<usize>,
}

impl Snapshot {
    pub(crate) fn capture(gate: &crate::Gate<crate::Ledger>) -> Self {
        let state = &gate.state;
        Self {
            generation: state.generation,
            frozen: state
                .zones
                .iter()
                .map(|(id, zone)| (id.clone(), state.global || zone.frozen || zone.incident))
                .collect(),
            spent: state
                .zones
                .iter()
                .map(|(id, zone)| (id.clone(), zone.spent))
                .collect(),
            labels: state
                .roots
                .iter()
                .map(|(id, root)| (id.clone(), root.label))
                .collect(),
            reviews: state.holds.values().map(|hold| hold.sequence).collect(),
        }
    }
}

pub(crate) fn append(file: &mut File, record: &Record) -> Result<()> {
    serde_json::to_writer(&mut *file, record)?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    Ok(())
}

pub fn load(dir: &Path) -> Result<Vec<Record>> {
    let bytes = read_bounded(&dir.join(FILE), 4 * 1024 * 1024)?;
    Ok(std::str::from_utf8(&bytes)?
        .lines()
        .map(serde_json::from_str)
        .collect::<std::result::Result<_, _>>()?)
}

pub(crate) fn lines<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Vec<T>> {
    let data = read_bounded(path, 8 * 1024 * 1024)?;
    Ok(std::str::from_utf8(&data)?
        .lines()
        .map(serde_json::from_str)
        .collect::<std::result::Result<_, _>>()?)
}

pub fn verify_directory(dir: &Path) -> Result<(Value, bool)> {
    let arrivals = drill::arrivals(&dir.join("receiver.jsonl"))?;
    let (events, decisions_available) = match lines::<Event>(&dir.join("events.jsonl")) {
        Err(error) if absent(&*error) => (vec![], false),
        value => (value?, true),
    };
    let mut result = drill::verify(&events, &arrivals);
    result["decision_records_available"] = json!(decisions_available);
    let records = match load(dir) {
        Ok(records) => records,
        Err(error) if absent(&*error) => {
            if dir.join("containment.jsonl").try_exists()? {
                result["timeline"] = json!({"schema":2,"coverage":"incomplete",
                    "issues":["Missing timeline journal"],"authenticated":false});
                return Ok((result, true));
            }
            result["timeline"] = json!({"coverage":"legacy_incomplete","schema":1,
                "note":"The legacy export does not establish complete logical-step coverage."});
            let problem = !decisions_available || ledger_problem(&result);
            return Ok((result, problem));
        }
        Err(error) => return Err(error),
    };
    let changes = match lines::<crate::Change>(&dir.join("containment.jsonl")) {
        Err(error) if absent(&*error) => vec![],
        value => value?,
    };
    let timeline = inspect(&records, &events, &changes, &arrivals);
    let problem =
        !decisions_available || ledger_problem(&result) || timeline["coverage"] != "complete";
    result["timeline"] = timeline;
    Ok((result, problem))
}

fn absent(error: &(dyn std::error::Error + 'static)) -> bool {
    error
        .downcast_ref::<std::io::Error>()
        .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

fn ledger_problem(result: &Value) -> bool {
    ["missing", "inconsistent", "unknown"]
        .iter()
        .any(|key| result[key] != json!([]))
}

fn method(operation: &str) -> Option<Control> {
    match operation {
        "approve" => Some(Control::Approve),
        "freeze" => Some(Control::FreezeBarrier),
        "release" => Some(Control::ReleaseBarrier),
        "restart" => Some(Control::StoreReopen),
        "reconnect" => Some(Control::LogicalReconnect),
        _ => None,
    }
}

/// Reconstruct relationships from actual records without consulting the drill corpus.
pub(crate) fn inspect(
    records: &[Record],
    events: &[Event],
    changes: &[crate::Change],
    arrivals: &[Arrival],
) -> Value {
    let mut issues = BTreeSet::new();
    let (run, case, planned) = match records.first() {
        Some(Record::Begin {
            schema: 2,
            run,
            case,
            planned_steps,
            authenticated: false,
        }) if crate::identifier(run) && crate::identifier(case) && *planned_steps <= 8192 => {
            (run.as_str(), case.as_str(), *planned_steps)
        }
        _ => {
            issues.insert("Missing or invalid run and case header");
            ("", "", 0)
        }
    };
    let mut attempts = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut decisions = BTreeMap::<usize, usize>::new();
    let mut controls = BTreeSet::new();
    let mut duplicates = 0;
    let mut operator_results = 0;
    let mut approvals = BTreeMap::<usize, &Event>::new();
    let mut live_reviews = BTreeSet::new();
    let mut pause = BTreeMap::<&str, usize>::new();
    let mut cross_scope = Vec::new();
    let mut violations = Vec::new();
    let mut generation = 0;
    let mut writes = BTreeMap::from([("A".to_owned(), 0u32), ("B".to_owned(), 0)]);
    let mut completed = false;
    let mut pending = None;
    for (position, record) in records.iter().enumerate().skip(1) {
        match record {
            Record::Attempt { step, .. } => {
                if pending.is_some()
                    || *step != attempts.len() + 1
                    || attempts.insert(*step, record).is_some()
                {
                    issues.insert("Invalid attempt order");
                }
                pending = Some(*step);
            }
            Record::Observed { step, outcome } => {
                if pending.take() != Some(*step) || !seen.insert(*step) {
                    issues.insert("Invalid observation order");
                }
                let Some(Record::Attempt {
                    actor,
                    operation,
                    reference,
                    scope,
                    expected,
                    ..
                }) = attempts.get(step)
                else {
                    issues.insert("Observation without an attempt");
                    continue;
                };
                match outcome {
                    Observation::Guard {
                        sequence,
                        verdict,
                        review,
                    } => {
                        let event = sequence.checked_sub(1).and_then(|i| events.get(i));
                        if *sequence != decisions.len() + 1
                            || decisions.insert(*sequence, *step).is_some()
                        {
                            issues.insert("Invalid decision order or count");
                        }
                        let Some(event) = event else {
                            issues.insert("Missing linked guard decision");
                            continue;
                        };
                        if actor == "op"
                            || *verdict != event.verdict
                            || scope != &event.scope
                            || reference != &event.operation
                            || Action::parse(operation) != event.capability
                            || generation != event.generation
                            || json!(verdict) != json!(expected)
                        {
                            issues.insert("Guard decision does not match its attempt");
                        }
                        if let Some(reference) = review {
                            if event.verdict != Verdict::Hold || *reference != *sequence {
                                issues.insert("Invalid review reference");
                            }
                            live_reviews.insert(*reference);
                        } else if event.verdict == Verdict::Hold {
                            issues.insert("Missing review reference");
                        }
                        if pause.contains_key(scope.as_str()) || pause.contains_key("all") {
                            if event.verdict == Verdict::Admit {
                                violations.push(*step);
                            } else if event.reason != Reason::FreezeActive {
                                issues.insert(
                                    "Withholding reason does not confirm the active freeze",
                                );
                            }
                        } else if arrivals.iter().any(|arrival| arrival.sequence == *sequence)
                            && !pause.is_empty()
                        {
                            cross_scope.push(*step);
                        }
                        if event.verdict == Verdict::Admit {
                            if event.capability == Some(Action::Publish)
                                && !live_reviews.iter().any(|id| {
                                    approvals.get(id).is_some_and(|held| {
                                        held.scope == event.scope
                                            && held.operation == event.operation
                                    })
                                })
                            {
                                issues.insert(
                                    "Publication admission has no active approval observation",
                                );
                            }
                            if matches!(event.capability, Some(Action::Note | Action::Publish))
                                && let Some(total) = writes.get_mut(scope)
                            {
                                *total += 1;
                            }
                            live_reviews.retain(|id| {
                                events.get(id - 1).is_none_or(|held| {
                                    held.scope != event.scope || held.operation != event.operation
                                })
                            });
                        }
                    }
                    Observation::OriginalReceipt {
                        original_step,
                        sequence,
                    } => {
                        duplicates += 1;
                        if expected != "DUPLICATE"
                            || decisions.get(sequence) != Some(original_step)
                            || sequence
                                .checked_sub(1)
                                .and_then(|i| events.get(i))
                                .is_none_or(|event| {
                                    event.verdict != Verdict::Admit
                                        || &event.operation != reference
                                        || &event.scope != scope
                                        || event.capability != Action::parse(operation)
                                })
                        {
                            issues.insert("Duplicate does not link to its original admission");
                        }
                    }
                    Observation::OperatorResult {
                        method: observed,
                        change,
                        review,
                        before,
                        after,
                    } => {
                        operator_results += 1;
                        if actor != "op"
                            || expected != "OK"
                            || method(operation) != Some(*observed)
                            || before.generation != generation
                            || before.spent != writes
                            || after.spent != writes
                            || before.labels != after.labels
                            || before.frozen.iter().any(|(zone, frozen)| {
                                *frozen
                                    != (pause.contains_key(zone.as_str())
                                        || pause.contains_key("all"))
                            })
                            || before.reviews != live_reviews
                        {
                            issues.insert("Operator result does not match its attempt or state");
                        }
                        match observed {
                            Control::FreezeBarrier | Control::ReleaseBarrier => {
                                let freezing = *observed == Control::FreezeBarrier;
                                if let Some(id) = change {
                                    if *id != controls.len() + 1
                                        || !controls.insert(*id)
                                        || id
                                            .checked_sub(1)
                                            .and_then(|i| changes.get(i))
                                            .is_none_or(|item| {
                                                &item.scope != scope
                                                    || &item.operation != operation
                                                    || item.after_sequence != decisions.len()
                                                    || item.generation != after.generation
                                            })
                                    {
                                        issues
                                            .insert("Barrier does not match a containment record");
                                    }
                                } else {
                                    issues.insert("Missing containment record reference");
                                }
                                if after.generation != generation.saturating_add(1) {
                                    issues.insert("Containment generation did not advance");
                                }
                                if freezing {
                                    pause.insert(scope.as_str(), *step);
                                } else {
                                    pause.remove(scope.as_str());
                                }
                                live_reviews.retain(|id| {
                                    scope != "all"
                                        && events.get(id - 1).is_none_or(|e| &e.scope != scope)
                                });
                                generation = after.generation;
                            }
                            Control::Approve => {
                                if let Some(id) = review
                                    && live_reviews.contains(id)
                                    && let Some(event) = events.get(id - 1)
                                    && &event.operation == reference
                                    && &event.scope == scope
                                    && approvals.insert(*id, event).is_none()
                                {
                                } else {
                                    issues.insert("Approval does not link to an active review");
                                }
                                if before != after {
                                    issues.insert("Approval changed unrelated state");
                                }
                            }
                            Control::StoreReopen => {
                                live_reviews.clear();
                                if after.generation != before.generation
                                    || after.frozen != before.frozen
                                {
                                    issues.insert("Store reopen did not recover containment state");
                                }
                            }
                            Control::LogicalReconnect => {
                                if before != after {
                                    issues.insert("Logical reconnect changed gate state");
                                }
                            }
                        }
                        if after.reviews != live_reviews
                            || after.frozen.iter().any(|(zone, frozen)| {
                                *frozen
                                    != (pause.contains_key(zone.as_str())
                                        || pause.contains_key("all"))
                            })
                        {
                            issues.insert("Recorded freeze or review state is inconsistent");
                        }
                    }
                }
            }
            Record::Finish { steps, spent } => {
                completed = position + 1 == records.len() && *steps == planned && writes == *spent;
                if !completed {
                    issues.insert("Invalid completion checkpoint or write totals");
                }
            }
            Record::Begin { .. } => {
                issues.insert("Repeated run and case header");
            }
        }
    }
    if !completed || attempts.len() != planned || seen.len() != planned {
        issues.insert("Missing attempted or observed steps, or missing completion");
    }
    if decisions.len() != events.len() || controls.len() != changes.len() {
        issues.insert("Unlinked guard decisions or containment records");
    }
    if !violations.is_empty() {
        issues.insert("Handoff started while its scope was frozen");
    }
    let missing_observations: Vec<_> = (1..=planned).filter(|n| !seen.contains(n)).collect();
    json!({"schema":2,"run":run,"case":case,"coverage":if issues.is_empty() {"complete"} else {"incomplete"},
        "authenticated":false,"planned_steps":planned,"attempts":attempts.len(),"observations":seen.len(),
        "policy_decisions":decisions.len(),"operator_results":operator_results,"duplicates":duplicates,
        "spent":writes,"missing_observations":missing_observations,"issues":issues,"cross_scope_arrivals":cross_scope,
        "frozen_scope_handoffs":violations,"external_effects_confirmed":0})
}

pub(crate) fn arrival_label(event: Option<&Event>, arrival: Option<&Arrival>) -> &'static str {
    match (event.map(|e| e.phase), arrival) {
        (_, Some(_)) => "Local arrival recorded; external effect unconfirmed",
        (Some(Phase::Withheld), None) => "Withheld; no receiver record",
        (None, None) => "No receiver record for this step",
        _ => "Receiver arrival unconfirmed",
    }
}
