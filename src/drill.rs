use crate::timeline::{self, Control, Observation, Record, Snapshot};
use crate::{
    Action, Arrival, EXAMPLE, Event, Gate, Ledger, Phase, Policy, Profile, Result, Verdict,
    read_bounded,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

pub const CORPUS: &str = include_str!("../fixtures/corpus.json");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Trace {
    case: String,
    steps: Vec<[String; 4]>,
    received: Vec<String>,
    spent: BTreeMap<String, u32>,
}

pub fn arrivals(path: &Path) -> Result<Vec<Arrival>> {
    let data = read_bounded(path, 2 * 1024 * 1024)?;
    std::str::from_utf8(&data)?
        .lines()
        .map(|line| Ok(serde_json::from_str(line)?))
        .collect()
}

pub fn verify(events: &[Event], arrivals: &[Arrival]) -> Value {
    let mut present = BTreeMap::<usize, Vec<&Arrival>>::new();
    for arrival in arrivals {
        present.entry(arrival.sequence).or_default().push(arrival);
    }
    let mut missing = Vec::new();
    let mut inconsistent = Vec::new();
    let mut unknown = Vec::new();
    let mut matched = 0;
    for (index, event) in events.iter().enumerate() {
        use crate::ReceiverEvidence;
        let evidence_level = match event.phase {
            Phase::Received => ReceiverEvidence::ArrivalAcknowledged,
            Phase::EffectConfirmed => ReceiverEvidence::EffectAcknowledged,
            _ => ReceiverEvidence::None,
        };
        if event.sequence != index + 1
            || event.schema != 1
            || event.mode != "enforce"
            || event.receiver_evidence != evidence_level
            || (event.verdict == Verdict::Admit) == (event.phase == Phase::Withheld)
        {
            inconsistent.push(event.sequence);
        }
        let records = present.remove(&event.sequence).unwrap_or_default();
        if matches!(event.phase, Phase::Unknown | Phase::HandoffStarted) {
            unknown.push(event.sequence);
        }
        if (records.is_empty()) && matches!(event.phase, Phase::Received | Phase::EffectConfirmed) {
            missing.push(event.sequence);
        }
        if event.verdict == Verdict::Admit
            && records.iter().any(|arrival| {
                arrival.operation == event.operation
                    && arrival.scope == event.scope
                    && Some(arrival.action) == event.capability
            })
        {
            matched += 1;
        }
        if records.len() > 1
            || records.iter().any(|arrival| {
                event.verdict != Verdict::Admit
                    || arrival.operation != event.operation
                    || arrival.scope != event.scope
                    || Some(arrival.action) != event.capability
            })
        {
            inconsistent.push(event.sequence);
        }
    }
    inconsistent.extend(present.keys().copied());
    for pair in arrivals.windows(2) {
        if pair[0].sequence >= pair[1].sequence {
            inconsistent.push(pair[1].sequence);
        }
    }
    inconsistent.sort_unstable();
    inconsistent.dedup();
    json!({"schema":1,"authenticated":false,"arrivals":arrivals.len(),
        "matched_unique_arrivals":matched,"missing":missing,"inconsistent":inconsistent,"unknown":unknown})
}

pub fn run(dir: &Path) -> Result<Value> {
    std::fs::create_dir(dir)?;
    let policy = Policy::parse(EXAMPLE.as_bytes())?;
    let traces: Vec<Trace> = serde_json::from_str(CORPUS)?;
    let run = format!(
        "r-{:x}-{:x}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    );
    let mut summary = Vec::new();
    let mut matrix = BTreeMap::<String, BTreeMap<String, usize>>::new();
    for trace in traces {
        let path = dir.join(&trace.case);
        std::fs::create_dir(&path)?;
        let ledger = path.join("receiver.jsonl");
        let state = path.join("gate");
        let mut gate = Gate::bootstrap(&state, policy.clone(), Ledger::create(&ledger)?)?;
        let mut journal = std::fs::File::create_new(path.join(timeline::FILE))?;
        timeline::append(
            &mut journal,
            &Record::Begin {
                schema: 2,
                run: run.clone(),
                case: trace.case.clone(),
                planned_steps: trace.steps.len(),
                authenticated: false,
            },
        )?;
        let mut reviews = BTreeMap::<String, (usize, String)>::new();
        let mut originals = BTreeMap::new();
        let mut bindings = BTreeMap::from([
            ("a", Profile::Parent),
            ("b", Profile::OtherWorkspace),
            ("c", Profile::Child),
        ]);
        for (index, [actor, operation, id, expected]) in trace.steps.iter().enumerate() {
            let step = index + 1;
            let now = index as u64;
            let scope = match (actor.as_str(), operation.as_str()) {
                ("op", "approve") => reviews.get(id).ok_or("missing review")?.1.clone(),
                ("op", "reconnect") => if id == "b" { "B" } else { "A" }.into(),
                ("op", _) => id.clone(),
                ("b", _) => "B".into(),
                _ => "A".into(),
            };
            timeline::append(
                &mut journal,
                &Record::Attempt {
                    step,
                    time: now,
                    actor: actor.clone(),
                    operation: operation.clone(),
                    reference: id.clone(),
                    scope,
                    expected: expected.clone(),
                },
            )?;
            let (observed, outcome) = if actor == "op" {
                let before = Snapshot::capture(&gate);
                let mut change = None;
                let mut review = None;
                let method = match operation.as_str() {
                    "approve" => {
                        let sequence = reviews.get(id).ok_or("missing review")?.0;
                        gate.approve(sequence, now)?;
                        review = Some(sequence);
                        Control::Approve
                    }
                    "freeze" | "release" => {
                        let freeze = operation == "freeze";
                        gate.contain(id, freeze)?;
                        change = Some(gate.changes().len());
                        if freeze {
                            Control::FreezeBarrier
                        } else {
                            Control::ReleaseBarrier
                        }
                    }
                    "restart" => {
                        drop(gate);
                        gate = Gate::open(&state, policy.clone(), Ledger::open(&ledger)?)?;
                        Control::StoreReopen
                    }
                    "reconnect" => {
                        let (binding, profile) = bindings
                            .remove_entry(id.as_str())
                            .ok_or("invalid reconnect binding")?;
                        bindings.insert(binding, profile);
                        Control::LogicalReconnect
                    }
                    _ => return Err("invalid trace control".into()),
                };
                let after = Snapshot::capture(&gate);
                (
                    "OK".to_owned(),
                    Observation::OperatorResult {
                        method,
                        change,
                        review,
                        before: Box::new(before),
                        after: Box::new(after),
                    },
                )
            } else {
                let profile = *bindings
                    .get(actor.as_str())
                    .ok_or("invalid trace binding")?;
                let outcome = gate.invoke(profile, id, Action::parse(operation), Some(now))?;
                let sequence = outcome.event.sequence;
                if let Some(review) = outcome.review_reference {
                    reviews.insert(id.clone(), (review, outcome.event.scope.clone()));
                }
                if outcome.duplicate {
                    (
                        "DUPLICATE".to_owned(),
                        Observation::OriginalReceipt {
                            original_step: *originals
                                .get(&sequence)
                                .ok_or("missing original receipt linkage")?,
                            sequence,
                        },
                    )
                } else {
                    originals.insert(sequence, step);
                    let verdict = outcome.event.verdict;
                    (
                        serde_json::to_value(verdict)?
                            .as_str()
                            .ok_or("invalid verdict")?
                            .into(),
                        Observation::Guard {
                            sequence,
                            verdict,
                            review: outcome.review_reference,
                        },
                    )
                }
            };
            timeline::append(&mut journal, &Record::Observed { step, outcome })?;
            *matrix
                .entry(expected.clone())
                .or_default()
                .entry(observed.clone())
                .or_default() += 1;
            if &observed != expected {
                return Err(format!(
                    "{} step {} expected {expected} observed {observed}",
                    trace.case,
                    index + 1
                )
                .into());
            }
        }
        let received = arrivals(&ledger)?;
        let ids: Vec<_> = received.iter().map(|a| &a.operation).collect();
        let evidence = verify(gate.events(), &received);
        if ids.into_iter().ne(trace.received.iter())
            || trace
                .spent
                .iter()
                .any(|(scope, n)| gate.spent(scope) != Some(*n))
            || ["missing", "inconsistent", "unknown"]
                .iter()
                .any(|k| evidence[k] != json!([]))
        {
            return Err("receiver, state or evidence differs from contract".into());
        }
        use std::io::Write;
        let mut export = std::fs::File::create_new(path.join("events.jsonl"))?;
        for event in gate.events() {
            serde_json::to_writer(&mut export, event)?;
            export.write_all(b"\n")?;
        }
        let mut changes = std::fs::File::create_new(path.join("containment.jsonl"))?;
        for change in gate.changes() {
            serde_json::to_writer(&mut changes, change)?;
            changes.write_all(b"\n")?;
        }
        let spent = Snapshot::capture(&gate).spent;
        timeline::append(
            &mut journal,
            &Record::Finish {
                steps: trace.steps.len(),
                spent: spent.clone(),
            },
        )?;
        let (evidence, problem) = timeline::verify_directory(&path)?;
        if problem {
            return Err("independent timeline verification failed".into());
        }
        summary.push(
            json!({"case":trace.case,"received":received.iter().map(|item|&item.operation).collect::<Vec<_>>(),"spent":spent,
            "events":gate.events(),"containment":gate.changes(),"verification":evidence}),
        );
    }
    Ok(
        json!({"schema":1,"profile":"synthetic_local","evidence_schema":2,"run":run,"passed":summary.len(),
        "matrix":matrix,"cases":summary}),
    )
}

pub fn html(dir: &Path, result: &Value) -> Result<()> {
    report(dir, dir, result)
}

pub fn render_export(source: &Path, destination: &Path) -> Result<()> {
    let result: Value = serde_json::from_slice(&read_bounded(
        &source.join("summary.json"),
        8 * 1024 * 1024,
    )?)?;
    std::fs::create_dir(destination)?;
    report(source, destination, &result)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

type ReportResults = (BTreeMap<String, (Value, bool)>, [u64; 5], Vec<String>);

fn report_results(source: &Path, result: &Value) -> Result<ReportResults> {
    let mut checked = BTreeMap::new();
    let mut totals = [0; 5];
    let mut problems = Vec::new();
    for case in result["cases"].as_array().ok_or("missing report cases")? {
        let name = case["case"]
            .as_str()
            .filter(|id| crate::identifier(id))
            .ok_or("invalid case name")?;
        let (audit, mut problem) = match timeline::verify_directory(&source.join(name)) {
            Ok(verified) => verified,
            Err(_) => (
                json!({"timeline":{"coverage":"unavailable"},"missing":[],"unknown":[],"inconsistent":[]}),
                true,
            ),
        };
        let timeline = &audit["timeline"];
        let coverage = timeline["coverage"].as_str().unwrap_or("unavailable");
        if timeline["schema"] == 2 && (timeline["run"] != result["run"] || timeline["case"] != name)
        {
            problem = true;
            problems.push(format!("{name}: unverified run or case identity"));
        } else if problem || coverage != "complete" {
            let detail = if let Some(step) = timeline["missing_observations"]
                .as_array()
                .and_then(|steps| steps.first())
            {
                format!("first missing observation at step {step}")
            } else if let Some(issue) = timeline["issues"]
                .as_array()
                .and_then(|issues| issues.first())
                .and_then(Value::as_str)
            {
                issue.to_owned()
            } else if audit["inconsistent"]
                .as_array()
                .is_some_and(|rows| !rows.is_empty())
            {
                format!("inconsistent receiver sequences {}", audit["inconsistent"])
            } else {
                format!("timeline {coverage}; inspect receiver and decision records")
            };
            problems.push(format!("{name}: {detail}"));
        }
        for (count, key) in totals.iter_mut().zip([
            "observations",
            "policy_decisions",
            "operator_results",
            "duplicates",
            "matched_unique_arrivals",
        ]) {
            *count += timeline
                .get(key)
                .unwrap_or(&audit[key])
                .as_u64()
                .unwrap_or(0);
        }
        if checked.insert(name.into(), (audit, problem)).is_some() {
            return Err("duplicate case identity".into());
        }
    }
    if checked.is_empty() {
        problems.push("No case evidence is available".into());
    }
    Ok((checked, totals, problems))
}

fn freeze_overview(file: &mut std::fs::File, path: &Path, audit: &Value) -> Result<()> {
    use std::io::Write;
    let journal = timeline::load(path)?;
    let decisions: Vec<Event> = timeline::lines(&path.join("events.jsonl"))?;
    let receiver = arrivals(&path.join("receiver.jsonl"))?;
    let observations: BTreeMap<_, _> = journal
        .iter()
        .filter_map(|item| match item {
            Record::Observed { step, outcome } => Some((*step, outcome)),
            _ => None,
        })
        .collect();
    writeln!(
        file,
        r#"<section id="freeze" class="feature"><h2>Scope A freeze timeline</h2><ol class="flow">"#
    )?;
    for item in &journal {
        let Record::Attempt {
            step,
            scope,
            operation,
            reference,
            ..
        } = item
        else {
            continue;
        };
        let control = audit["timeline"]["cross_scope_arrivals"]
            .as_array()
            .is_some_and(|entries| entries.contains(&json!(step)));
        let (label, detail, class) = match observations.get(step) {
            Some(Observation::OperatorResult {
                method,
                before,
                after,
                ..
            }) => {
                let (label, class) = match method {
                    Control::FreezeBarrier => ("Freeze acknowledged", "barrier"),
                    Control::ReleaseBarrier => ("Release acknowledged", "barrier"),
                    Control::StoreReopen => ("Store reopened in the same process", ""),
                    Control::Approve => ("Review acknowledged", ""),
                    Control::LogicalReconnect => ("Simulated reconnect", ""),
                };
                (
                    label,
                    format!("Generation {} to {}", before.generation, after.generation),
                    class,
                )
            }
            Some(Observation::Guard {
                sequence, verdict, ..
            }) => {
                let event = decisions
                    .get(sequence - 1)
                    .ok_or("missing freeze decision")?;
                if receiver.iter().any(|arrival| arrival.sequence == *sequence) {
                    (
                        "Local arrival",
                        if control {
                            "Positive control outside the frozen scope".into()
                        } else {
                            "Matched receiver record".into()
                        },
                        if control { "positive" } else { "" },
                    )
                } else {
                    (
                        "Guard decision",
                        format!("{verdict:?} · {}", reason_label(event.reason)),
                        "withheld",
                    )
                }
            }
            _ => ("Outcome unavailable", String::new(), ""),
        };
        writeln!(
            file,
            r#"<li class="{class}"><span>{step}</span><code>{} / {}</code><strong>{}</strong><span>{}</span><small>{}</small></li>"#,
            escape(scope),
            escape(reference),
            escape(label),
            escape(&detail),
            escape(operation)
        )?;
    }
    writeln!(
        file,
        "</ol><p>Previously started work may finish after a freeze. This timeline checks new handoff starts separately from local arrivals.</p></section>"
    )?;
    Ok(())
}

fn reason_label(reason: crate::Reason) -> String {
    let plain = match reason {
        crate::Reason::Quota => "The write quota for this scope or root has been reached",
        crate::Reason::LabelLimit => "The operation would cross the scope's classification limit",
        crate::Reason::FreezeActive => "An active freeze withholds new requests in this scope",
        _ => {
            return serde_json::to_value(reason)
                .expect("serializable reason")
                .as_str()
                .expect("reason code")
                .to_owned();
        }
    };
    let code = serde_json::to_value(reason).expect("serializable reason");
    format!("{plain} ({})", code.as_str().expect("reason code"))
}

fn report(source: &Path, destination: &Path, result: &Value) -> Result<()> {
    use std::io::Write;
    let (checks, totals, problems) = report_results(source, result)?;
    let mut file = std::fs::File::create_new(destination.join("report.html"))?;
    writeln!(
        file,
        r##"<!doctype html>
<html lang="en" dir="ltr">
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="description" content="Synthetic containment exercise and independently recorded local arrivals">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<title>AegisSec Gate containment report</title>
<style>
* {{box-sizing:border-box}}
body {{font:1rem/1.5 system-ui;margin:auto;max-width:74rem;padding:clamp(.85rem,3vw,2.25rem);color:#172846;background:#f4f7fb}}
header {{display:flex;flex-wrap:wrap;justify-content:space-between;gap:.6rem;border-bottom:1px solid #cbd8e6;padding-bottom:.75rem}}
nav a {{margin-inline-end:1rem;color:#255a9c}}
h1 {{font-size:clamp(1.65rem,4vw,2.65rem);line-height:1.12}}
.metrics {{background:#142944;color:#fff;border-radius:.8rem;display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,10rem),1fr));padding:.9rem;gap:.4rem}}
.metrics div {{padding:.35rem .6rem}}
.metrics dd {{font-size:1.65rem}}
.feature,.case,.notice {{background:white;border:1px solid #cbd8e6;border-radius:.8rem;padding:clamp(.75rem,2vw,1.25rem);margin-block:1rem}}
.notice.bad {{border-inline-start:5px solid #a43d21}}
.flow {{margin:0;padding:0;list-style:none}}
.flow li {{display:grid;grid-template-columns:2rem minmax(0,6rem) minmax(0,1fr) minmax(0,1fr);gap:.25rem .5rem;padding:.5rem;border-bottom:1px solid #d7e1eb}}
.flow li small {{grid-column:3 / -1}}
.flow .positive {{background:#e9f8ef}}
.flow .barrier {{background:#e8f0fd}}
.flow .withheld {{background:#fff3e4}}
@media(max-width:600px) {{.metrics {{grid-template-columns:repeat(2,minmax(0,1fr))}} .flow li {{grid-template-columns:1.5rem minmax(0,1fr) minmax(0,1.6fr)}} .flow li small,.flow li strong+span {{grid-column:3}}}}
article {{background:white;border:1px solid #8b97a6;border-inline-start:5px solid #425f83;border-radius:.4rem;margin:.6rem 0;padding:.65rem;overflow-wrap:anywhere}}
article.positive {{border-inline-start-color:#047247;background:#e9f8ef}}
article.barrier {{border-inline-start-color:#974800;background:#fff3e4}}
.grid {{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,12rem),1fr));gap:.25rem .8rem}}
dt {{font-weight:650}} dd {{margin:0}} dl {{margin:.5rem 0}}
code {{unicode-bidi:isolate;direction:ltr;overflow-wrap:anywhere}}
summary {{cursor:pointer;font-weight:650}} :focus-visible {{outline:3px solid #164fc4;outline-offset:3px}}
</style></head>
<body><header><strong>AegisSec Gate</strong><nav aria-label="Report navigation"><a href="#main">Overview</a><a href="#cases">Cases</a><a href="#qualification">Qualification</a></nav></header>
<main id="main"><h1>Local containment evidence</h1>
<p>Unsigned evidence. The receiver ledger establishes local arrival. A business effect requires separate evidence.</p>
 "##
    )?;
    let profile = result["profile"].as_str().unwrap_or("Unavailable");
    let run = result["run"].as_str().unwrap_or("Unavailable");
    let status = if problems.is_empty() {
        "Complete"
    } else {
        "Needs review"
    };
    writeln!(
        file,
        r#"<p>Profile <code>{}</code> · Run <code>{}</code> · Timeline <strong>{status}</strong></p><dl class="metrics">"#,
        escape(profile),
        escape(run)
    )?;
    for (key, label, total) in [
        ("steps", "Ordered steps", totals[0]),
        ("decisions", "Policy decisions", totals[1]),
        ("controls", "Control results", totals[2]),
        ("duplicates", "Linked duplicates", totals[3]),
        ("arrivals", "Matched receiver arrivals", totals[4]),
        ("effects", "Confirmed external effects", 0),
    ] {
        writeln!(
            file,
            r#"<div><dt>{label}</dt><dd id="count-{key}">{total}</dd></div>"#
        )?;
    }
    writeln!(file, "</dl>")?;
    if !problems.is_empty() {
        writeln!(
            file,
            r#"<aside class="notice bad"><strong>Evidence needs review</strong><p>{}</p></aside>"#,
            escape(&problems[0])
        )?;
    }
    writeln!(
        file,
        r#"<aside id="qualification" class="notice"><strong>Separate qualification</strong><p>This report has no process recovery, operator socket, browser, or timing results attached. Those checks require separate evidence.</p></aside>"#
    )?;
    if let Some((audit, false)) = checks.get("freeze_survives_restart")
        && audit["timeline"]["coverage"] == "complete"
    {
        freeze_overview(&mut file, &source.join("freeze_survives_restart"), audit)?;
    }
    writeln!(
        file,
        r#"<section id="cases"><h2>Case records</h2><p>Expand a case to review its evidence.</p></section>"#
    )?;
    for case in result["cases"].as_array().ok_or("missing report cases")? {
        let name = case["case"]
            .as_str()
            .filter(|text| crate::identifier(text))
            .ok_or("invalid case name")?;
        let case_dir = source.join(name);
        let (verified, evidence_problem) = &checks[name];
        let verification = &verified["timeline"];
        let coverage = if verification["schema"] == 2
            && verification["coverage"] == "complete"
            && (verification["case"] != name || verification["run"] != result["run"])
        {
            "unverified run or case identity"
        } else if result["evidence_schema"] == 2 && verification["coverage"] == "legacy_incomplete"
        {
            "missing"
        } else {
            verification["coverage"].as_str().unwrap_or("unavailable")
        };
        writeln!(
            file,
            r#"<details class="case" id="{}"><summary><code>{}</code> · {} local arrivals</summary><p>Timeline coverage <strong>{}</strong>. Receiver ledger records {}. External effects confirmed 0.</p>"#,
            escape(name),
            escape(name),
            verified["matched_unique_arrivals"].as_u64().unwrap_or(0),
            escape(coverage),
            verified["arrivals"].as_u64().unwrap_or(0)
        )?;
        writeln!(
            file,
            "<p>Uniquely matched receiver arrivals {}.</p>",
            verified["matched_unique_arrivals"].as_u64().unwrap_or(0)
        )?;
        if verified["missing"] != json!([])
            || verified["inconsistent"] != json!([])
            || verified["unknown"] != json!([])
        {
            writeln!(
                file,
                "<p>Receiver evidence needs review. Missing {}, inconsistent {}, unconfirmed {}.</p>",
                escape(&verified["missing"].to_string()),
                escape(&verified["inconsistent"].to_string()),
                escape(&verified["unknown"].to_string())
            )?;
        }
        if coverage == "unavailable" {
            writeln!(
                file,
                "<p>Evidence files unavailable or unreadable.</p></details>"
            )?;
            continue;
        }
        let receiver = arrivals(&case_dir.join("receiver.jsonl"))?;
        let events: Vec<Event> = if verified["decision_records_available"] == false {
            writeln!(file, "<p>Guard decision records unavailable.</p>")?;
            vec![]
        } else {
            timeline::lines(&case_dir.join("events.jsonl"))?
        };
        if coverage == "legacy_incomplete" || coverage == "missing" {
            writeln!(
                file,
                "<p>Complete logical-step coverage is unavailable. Recorded policy decisions and receiver records follow.</p><ol>"
            )?;
            for event in &events {
                let arrival = receiver.iter().find(|item| item.sequence == event.sequence);
                writeln!(
                    file,
                    "<li>Scope {}. Operation <code>{}</code>. Decision {:?}. Reason {:?}. {}.</li>",
                    escape(&event.scope),
                    escape(&event.operation),
                    event.verdict,
                    event.reason,
                    timeline::arrival_label(Some(event), arrival)
                )?;
            }
            writeln!(file, "</ol>")?;
            if let Some(boundaries) = case["containment"].as_array()
                && !boundaries.is_empty()
            {
                writeln!(file, "<h3>Legacy containment records</h3><ul>")?;
                for boundary in boundaries {
                    writeln!(
                        file,
                        "<li>Scope {}. Operation {}. After guard sequence {}.</li>",
                        escape(boundary["scope"].as_str().unwrap_or("Unavailable")),
                        escape(boundary["operation"].as_str().unwrap_or("Unavailable")),
                        boundary["after_sequence"]
                            .as_u64()
                            .map_or_else(|| "Unavailable".into(), |n| n.to_string())
                    )?;
                }
                writeln!(file, "</ul>")?;
            }
            writeln!(file, "</details>")?;

            continue;
        }
        if coverage != "complete" {
            writeln!(
                file,
                "<p>Verification issues: {}</p>",
                escape(&verification["issues"].to_string())
            )?;
        }
        let journal = match timeline::load(&case_dir) {
            Ok(journal) => journal,
            Err(error)
                if error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
            {
                vec![]
            }
            Err(error) => return Err(error),
        };
        let mut observations = BTreeMap::new();
        for record in &journal {
            if let Record::Observed { step, outcome } = record {
                observations.insert(*step, outcome);
            }
        }
        let cross_scope = verification["cross_scope_arrivals"].as_array();
        for record in &journal {
            let Record::Attempt {
                step,
                operation,
                reference,
                scope,
                expected,
                ..
            } = record
            else {
                continue;
            };
            let observation = observations.get(step).copied();
            let observed_decision = if let Some(Observation::Guard { sequence, .. }) = observation {
                sequence.checked_sub(1).and_then(|index| events.get(index))
            } else {
                None
            };
            let arrival = observed_decision.and_then(|event| {
                receiver.iter().find(|item| {
                    item.sequence == event.sequence
                        && item.scope == event.scope
                        && item.operation == event.operation
                })
            });
            let positive = !*evidence_problem
                && coverage == "complete"
                && cross_scope.is_some_and(|steps| steps.contains(&json!(step)));
            let barrier = matches!(
                observation,
                Some(Observation::OperatorResult {
                    method: Control::FreezeBarrier | Control::ReleaseBarrier,
                    ..
                })
            );
            let class = if positive {
                "positive"
            } else if barrier {
                "barrier"
            } else {
                ""
            };
            writeln!(
                file,
                "<article class=\"{class}\"><h3>Step {step} · {}</h3>",
                escape(operation)
            )?;
            if positive {
                writeln!(
                    file,
                    "<p><strong>Positive control: receiver arrival in a scope outside the active freeze.</strong></p>"
                )?;
            }
            let (decision, reason, delivery, source) = match observation {
                Some(Observation::Guard { verdict, .. }) => (
                    format!("{verdict:?}"),
                    observed_decision
                        .map_or_else(|| "Unavailable".into(), |event| reason_label(event.reason)),
                    observed_decision.map_or_else(
                        || "Unavailable".into(),
                        |event| format!("{:?}", event.phase),
                    ),
                    "Guard decision",
                ),
                Some(Observation::OriginalReceipt {
                    original_step,
                    sequence,
                }) => (
                    "Duplicate".into(),
                    format!(
                        "Original admission at step {original_step}, guard sequence {sequence}"
                    ),
                    "Original receipt returned; no new handoff or charge".into(),
                    "Guard duplicate response",
                ),
                Some(Observation::OperatorResult {
                    method,
                    review,
                    before,
                    after,
                    ..
                }) => {
                    let label = match method {
                        Control::Approve => "Review approved",
                        Control::FreezeBarrier => "Freeze barrier acknowledged",
                        Control::ReleaseBarrier => "Release barrier acknowledged",
                        Control::StoreReopen => {
                            "Store reopened in the same process; transport unchanged"
                        }
                        Control::LogicalReconnect => {
                            "Logical reconnect simulated; no new transport"
                        }
                    };
                    let invalidated: Vec<_> =
                        before.reviews.difference(&after.reviews).copied().collect();
                    writeln!(
                        file,
                        "<p><strong>{label}.</strong> State generation {} to {}. {}.</p>",
                        before.generation,
                        after.generation,
                        if invalidated.is_empty() {
                            "No review references invalidated".into()
                        } else {
                            format!("Invalidated review references {invalidated:?}")
                        }
                    )?;
                    if let Some(reference) = review {
                        writeln!(
                            file,
                            "<p>Opaque review reference <code>{reference}</code>.</p>"
                        )?;
                    }
                    if *method == Control::FreezeBarrier {
                        let prior: Vec<_> = journal
                            .iter()
                            .filter_map(|record| match record {
                                Record::Observed {
                                    step: prior,
                                    outcome: Observation::Guard { sequence, .. },
                                } if prior < step => sequence
                                    .checked_sub(1)
                                    .and_then(|index| events.get(index))
                                    .filter(|event| {
                                        event.verdict == Verdict::Admit
                                            && (&event.scope == scope || scope == "all")
                                    })
                                    .map(|event| escape(&event.operation)),
                                _ => None,
                            })
                            .collect();
                        writeln!(
                            file,
                            "<p>Previously started operations in scope: {}.</p>",
                            if prior.is_empty() {
                                "none recorded".into()
                            } else {
                                prior.join(", ")
                            }
                        )?;
                    }
                    (
                        "Acknowledged".into(),
                        label.into(),
                        "No request delivery".into(),
                        "Operator API or fixture driver",
                    )
                }
                None => (
                    "Unconfirmed".into(),
                    "Observation unavailable".into(),
                    "Unavailable".into(),
                    "Driver attempt only",
                ),
            };
            writeln!(
                file,
                "<dl class=\"grid\"><div><dt>Scope</dt><dd><code>{}</code></dd></div><div><dt>Operation reference</dt><dd><code>{}</code></dd></div><div><dt>Expected outcome</dt><dd>{}</dd></div><div><dt>Decision or result</dt><dd>{}</dd></div><div><dt>Reason</dt><dd>{}</dd></div><div><dt>Delivery status</dt><dd>{}</dd></div><div><dt>Evidence source</dt><dd>{}</dd></div></dl>",
                escape(scope),
                escape(reference),
                escape(expected),
                escape(&decision),
                escape(&reason),
                escape(&delivery),
                escape(source)
            )?;
            writeln!(
                file,
                "<p>{}</p><details><summary>Evidence details for step {step}</summary><p>Driver attempt {step}. {}</p></details></article>",
                timeline::arrival_label(observed_decision, arrival),
                arrival.map_or_else(
                    || "No new independent arrival record".into(),
                    |item| format!("Separate receiver ledger, guard sequence {}", item.sequence)
                )
            )?;
        }
        writeln!(file, "</details>")?;
    }
    writeln!(
        file,
        r#"<section aria-label="Timeline legend"><h2>Legend</h2><ul>
<li>Attempt: the driver's recorded request and expected outcome.</li>
<li>Observation: what the guard or operator returned after the request.</li>
<li>Arrival: a separate record from the local receiver, distinct from external effect confirmation.</li>
<li>Barrier: an acknowledged scope freeze or release. A freeze blocks new handoffs under the recorded conditions. Previously started work is separate from the barrier and may continue.</li>
</ul></section>
</main></body></html>"#
    )?;
    Ok(())
}
