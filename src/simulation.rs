//! Disposable policy experiments. This module has no receiver.
use crate::{Action, Facts, Label, Policy, Result, Verdict, decide, read_bounded};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    schema: u32,
    read: bool,
    restricted: bool,
    note: bool,
    publish: bool,
}
impl Catalog {
    pub const BASE: Self = Self {
        schema: 1,
        read: true,
        restricted: true,
        note: true,
        publish: true,
    };
    pub fn load(path: &Path) -> Result<Self> {
        let value: Self = serde_json::from_slice(&read_bounded(path, 8192)?)?;
        if value.schema != 1 {
            return Err("unsupported simulation catalog schema".into());
        }
        Ok(value)
    }
    fn mapped(self, a: Action) -> bool {
        match a {
            Action::Read => self.read,
            Action::Restricted => self.restricted,
            Action::Note => self.note,
            Action::Publish => self.publish,
            Action::ReleaseMarker => false,
        }
    }
}

fn run(policy: &Policy, catalog: Catalog) -> Value {
    let mut facts = Facts {
        frozen: false,
        permitted: true,
        label: Label::Public,
        root_spent: 0,
        zone_spent: 0,
        reviewed: false,
    };
    let mut rows = Vec::new();
    for (index, (action, reviewed)) in [
        (Action::Publish, false),
        (Action::Publish, true),
        (Action::Restricted, false),
        (Action::Note, false),
        (Action::Publish, true),
        (Action::Note, false),
        (Action::Read, false),
    ]
    .into_iter()
    .enumerate()
    {
        facts.reviewed = reviewed;
        let (verdict, reason) = if catalog.mapped(action) {
            let (decision, reason) = decide(policy, Some(action), facts);
            (decision, Some(reason))
        } else {
            (Verdict::Indeterminate, None)
        };
        let guidance = reason.map(|value| value.guidance());
        rows.push(
            json!({"step":index+1,"action":action,"verdict":verdict,"reason":reason,
            "unresolved_mapping":reason.is_none(),"revision":policy.revision,
            "owner":guidance.map(|pair|pair.0),"remediation":guidance.map(|pair|pair.1),
            "verify":"aegissec-gate drill ./synthetic-drill"}),
        );
        if verdict == Verdict::Admit {
            let rule = policy.rule(action);
            facts.zone_spent += rule.cost;
            facts.root_spent += rule.cost;
            facts.label = facts.label.max(rule.label);
        }
    }
    json!({"mode":"simulate","policy_digest":policy.digest(),"mapping":{
        "read":catalog.read,"restricted":catalog.restricted,"note":catalog.note,"publish":catalog.publish
    },"rows":rows,"spent":facts.zone_spent})
}

pub fn simulate(policy: &Policy) -> Value {
    run(policy, Catalog::BASE)
}

pub fn compare(base: &Policy, candidate: &Policy, catalog: Catalog) -> Value {
    let arms = [
        run(base, Catalog::BASE),
        run(candidate, Catalog::BASE),
        run(base, catalog),
        run(candidate, catalog),
    ];
    let baseline = arms[0]["rows"].as_array().expect("generated rows");
    let differences: Vec<_> = arms
        .iter()
        .skip(1)
        .map(|arm| {
            let rows = arm["rows"].as_array().expect("generated rows");
            let changed: Vec<_> = baseline
                .iter()
                .zip(rows)
                .filter(|(a, b)| a["verdict"] != b["verdict"])
                .map(|(a, b)| json!({"step":a["step"],"before":a["verdict"],"after":b["verdict"]}))
                .collect();
            let count = |kind: &str| changed.iter().filter(|v| v["after"] == kind).count();
            json!({"first_divergence":changed.first().map(|v| &v["step"]),"changed":changed,
            "new_holds":count("HOLD"),"new_denials":count("DENY"),"new_admissions":count("ADMIT"),
            "unresolved":rows.iter().filter(|v|v["unresolved_mapping"]==true).count()})
        })
        .collect();
    json!({"mode":"simulate","arms":arms,"compared_to_baseline":differences,
        "interpretation":"Later decision differences include previous state differences."})
}
