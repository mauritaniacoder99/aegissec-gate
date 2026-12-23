use aegissec_gate::*;
use std::{
    fs,
    sync::{Arc, Barrier, Mutex},
    thread,
};

#[derive(Default)]
struct Sink(Vec<Arrival>);
impl Receiver for Sink {
    fn start(&mut self, item: &Arrival) -> Result<Acknowledgement> {
        self.0.push(item.clone());
        Ok(Acknowledgement::Received)
    }
}

fn policy() -> Policy {
    Policy::parse(EXAMPLE.as_bytes()).unwrap()
}

#[test]
fn gold_corpus_with_durable_receiver() {
    let temp = tempfile::tempdir().unwrap();
    let result = drill::run(
        &temp
            .path()
            .join("\u{0627}\u{062e}\u{062a}\u{0628}\u{0627}\u{0631} gate"),
    )
    .unwrap();
    assert_eq!(result["passed"], 6);
}

#[test]
fn strict_policy_and_canonical_digest() {
    assert!(
        Policy::parse(
            EXAMPLE
                .replace("\"schema\": 1", "\"schema\": 1,\"schema\": 1")
                .as_bytes()
        )
        .is_err()
    );
    assert!(Policy::parse(EXAMPLE.replace("\"cost\":0", "\"cost\":-1").as_bytes()).is_err());
    assert!(
        Policy::parse(
            EXAMPLE
                .replace("\"schema\": 1", "\"schema\": 1,\"unknown\": 1")
                .as_bytes()
        )
        .is_err()
    );
    assert_eq!(
        policy().digest(),
        Policy::parse(EXAMPLE.replace('\n', "\r\n").as_bytes())
            .unwrap()
            .digest()
    );
}

#[test]
fn concurrent_final_unit_and_outer_cap() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("state");
    let ledger = temp.path().join("receiver.jsonl");
    let mut gate = Gate::bootstrap(&state, policy(), Ledger::create(&ledger).unwrap()).unwrap();
    assert!(Gate::open(&state, policy(), Sink::default()).is_err());
    assert_eq!(
        gate.invoke(Profile::SecondRoot, "seed", Some(Action::Note), Some(0))
            .unwrap()
            .event
            .verdict,
        Verdict::Admit
    );
    let gate = Arc::new(Mutex::new(gate));
    let barrier = Arc::new(Barrier::new(100));
    let outcomes = thread::scope(|scope| {
        (0..100)
            .map(|index| {
                let gate = Arc::clone(&gate);
                let barrier = Arc::clone(&barrier);
                scope.spawn(move || {
                    barrier.wait();
                    gate.lock()
                        .unwrap()
                        .invoke(
                            Profile::Child,
                            &format!("n{index}"),
                            Some(Action::Note),
                            Some(1),
                        )
                        .unwrap()
                        .event
                        .verdict
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|task| task.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(outcomes.iter().filter(|v| **v == Verdict::Admit).count(), 1);
    assert_eq!(outcomes.iter().filter(|v| **v == Verdict::Deny).count(), 99);
    assert_eq!(drill::arrivals(&ledger).unwrap().len(), 2);
    assert_eq!(gate.lock().unwrap().spent("A"), Some(2));
}

#[test]
fn missing_state_and_audit_failure_do_not_dispatch() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("state");
    let ledger = temp.path().join("receiver.jsonl");
    let mut gate = Gate::bootstrap(&state, policy(), Ledger::create(&ledger).unwrap()).unwrap();
    fs::create_dir(state.join("next.json")).unwrap();
    assert!(
        gate.invoke(Profile::Parent, "n1", Some(Action::Note), Some(0))
            .is_err()
    );
    assert!(drill::arrivals(&ledger).unwrap().is_empty());
    drop(gate);
    fs::remove_file(state.join("state.json")).unwrap();
    assert!(Gate::open(&state, policy(), Sink::default()).is_err());
    assert!(Gate::bootstrap(&state, policy(), Sink::default()).is_err());
}

struct DroppedAck(Ledger);
impl Receiver for DroppedAck {
    fn start(&mut self, arrival: &Arrival) -> Result<Acknowledgement> {
        self.0.start(arrival)?;
        Err("synthetic dropped acknowledgement".into())
    }
}

#[test]
fn unresolved_delivery_retains_charge_and_never_retries() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("state");
    let ledger = temp.path().join("receiver.jsonl");
    let mut gate = Gate::bootstrap(
        &state,
        policy(),
        DroppedAck(Ledger::create(&ledger).unwrap()),
    )
    .unwrap();
    assert_eq!(
        gate.invoke(Profile::Parent, "n1", Some(Action::Note), Some(0))
            .unwrap()
            .event
            .phase,
        Phase::Unknown
    );
    drop(gate);
    let mut gate = Gate::open(&state, policy(), Ledger::open(&ledger).unwrap()).unwrap();
    let duplicate = gate
        .invoke(Profile::Parent, "n1", Some(Action::Note), Some(0))
        .unwrap();
    assert!(duplicate.duplicate);
    assert_eq!(duplicate.event.phase, Phase::Unknown);
    assert_eq!(gate.spent("A"), Some(1));
    assert_eq!(drill::arrivals(&ledger).unwrap().len(), 1);
    assert_eq!(
        gate.invoke(Profile::Parent, "n1", Some(Action::Read), Some(0))
            .unwrap()
            .event
            .reason,
        Reason::ConflictingId
    );
    let child = gate
        .invoke(Profile::Child, "n1", Some(Action::Read), Some(0))
        .unwrap();
    assert!(!child.duplicate);
    assert_eq!(child.event.reason, Reason::ConflictingId);
    assert_eq!(drill::arrivals(&ledger).unwrap().len(), 1);
}

#[test]
fn review_clock_epoch_and_global_domination() {
    let temp = tempfile::tempdir().unwrap();
    let mut gate = Gate::bootstrap(&temp.path().join("state"), policy(), Sink::default()).unwrap();
    let action = Some(Action::Publish);
    assert_eq!(
        gate.invoke(Profile::Parent, "p", action, None)
            .unwrap()
            .event
            .reason,
        Reason::ClockUnavailable
    );
    let hold = gate.invoke(Profile::Parent, "p", action, Some(0)).unwrap();
    assert!(gate.approve(hold.event.sequence, 120).is_err());
    let fresh = gate
        .invoke(Profile::Parent, "p", action, Some(120))
        .unwrap();
    gate.approve(fresh.event.sequence, 121).unwrap();
    gate.contain("all", true).unwrap();
    gate.contain("A", false).unwrap();
    assert_eq!(
        gate.invoke(Profile::Parent, "p", action, Some(122))
            .unwrap()
            .event
            .reason,
        Reason::FreezeActive
    );
    gate.contain("all", false).unwrap();
    assert_eq!(
        gate.invoke(Profile::Parent, "p", action, Some(123))
            .unwrap()
            .event
            .verdict,
        Verdict::Hold
    );
}

struct BreakReceipt {
    ledger: Ledger,
    state: std::path::PathBuf,
}
impl Receiver for BreakReceipt {
    fn start(&mut self, arrival: &Arrival) -> Result<Acknowledgement> {
        self.ledger.start(arrival)?;
        fs::create_dir(self.state.join("next.json"))?;
        Ok(Acknowledgement::Received)
    }
}

#[test]
fn restart_between_receiver_and_receipt_commit() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("state");
    let ledger = temp.path().join("receiver.jsonl");
    let mut gate = Gate::bootstrap(
        &state,
        policy(),
        BreakReceipt {
            ledger: Ledger::create(&ledger).unwrap(),
            state: state.clone(),
        },
    )
    .unwrap();
    assert!(
        gate.invoke(Profile::Parent, "n1", Some(Action::Note), Some(1))
            .is_err()
    );
    assert!(gate.contain("A", true).is_err());
    drop(gate);
    fs::remove_dir(state.join("next.json")).unwrap();
    let mut gate = Gate::open(&state, policy(), Ledger::open(&ledger).unwrap()).unwrap();
    assert_eq!(gate.events()[0].phase, Phase::Unknown);
    assert_eq!(gate.spent("A"), Some(1));
    assert!(
        gate.invoke(Profile::Parent, "n1", Some(Action::Note), Some(1))
            .unwrap()
            .duplicate
    );
    assert_eq!(drill::arrivals(&ledger).unwrap().len(), 1);
}

#[test]
fn independent_ledger_verification_detects_missing_and_duplicate() {
    let dir = tempfile::tempdir().unwrap();
    let ledger = dir.path().join("receiver.jsonl");
    let mut gate = Gate::bootstrap(
        &dir.path().join("gate"),
        policy(),
        Ledger::create(&ledger).unwrap(),
    )
    .unwrap();
    gate.invoke(Profile::Parent, "n1", Some(Action::Note), Some(1))
        .unwrap();
    let mut arrivals = drill::arrivals(&ledger).unwrap();
    assert_eq!(
        drill::verify(gate.events(), &[])["missing"],
        serde_json::json!([1])
    );
    arrivals.push(arrivals[0].clone());
    assert_eq!(
        drill::verify(gate.events(), &arrivals)["inconsistent"],
        serde_json::json!([1])
    );
}

#[test]
fn incident_latch_and_alert_only_have_distinct_operator_effects() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("state");
    let ledger = temp.path().join("receiver.jsonl");
    let mut gate = Gate::bootstrap(&state, policy(), Ledger::create(&ledger).unwrap()).unwrap();
    gate.incident("A", Incident::AlertOnly).unwrap();
    assert_eq!(gate.changes()[0].operation, "incident_alert_only");
    assert_eq!(
        gate.invoke(Profile::Child, "r1", Some(Action::Read), Some(1))
            .unwrap()
            .event
            .verdict,
        Verdict::Admit
    );
    gate.incident("A", Incident::Latch).unwrap();
    drop(gate);
    let mut gate = Gate::open(&state, policy(), Ledger::open(&ledger).unwrap()).unwrap();
    gate.contain("A", false).unwrap();
    assert_eq!(
        gate.invoke(Profile::Child, "r2", Some(Action::Read), Some(1))
            .unwrap()
            .event
            .verdict,
        Verdict::Deny
    );
    gate.incident("A", Incident::Clear).unwrap();
    assert_eq!(
        gate.invoke(Profile::Child, "r3", Some(Action::Read), Some(1))
            .unwrap()
            .event
            .verdict,
        Verdict::Admit
    );
    assert_eq!(drill::arrivals(&ledger).unwrap().len(), 2);
}

struct PausedStart {
    entering: Arc<Barrier>,
    finish: Arc<Barrier>,
    ledger: Ledger,
}
impl Receiver for PausedStart {
    fn start(&mut self, arrival: &Arrival) -> Result<Acknowledgement> {
        self.entering.wait();
        self.finish.wait();
        self.ledger.start(arrival)
    }
}

#[test]
fn freeze_and_reserved_local_start_share_one_barrier() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("state");
    let ledger = temp.path().join("receiver.jsonl");
    let entering = Arc::new(Barrier::new(2));
    let finish = Arc::new(Barrier::new(2));
    let gate = Mutex::new(
        Gate::bootstrap(
            &state,
            policy(),
            PausedStart {
                entering: Arc::clone(&entering),
                finish: Arc::clone(&finish),
                ledger: Ledger::create(&ledger).unwrap(),
            },
        )
        .unwrap(),
    );
    thread::scope(|scope| {
        let admitted = scope.spawn(|| {
            gate.lock()
                .unwrap()
                .invoke(Profile::Parent, "r1", Some(Action::Read), Some(1))
                .unwrap()
        });
        entering.wait();
        assert!(drill::arrivals(&ledger).unwrap().is_empty());
        assert!(gate.try_lock().is_err());
        let gate = &gate;
        let freezer = scope.spawn(move || gate.lock().unwrap().contain("A", true).unwrap());
        finish.wait();
        assert_eq!(admitted.join().unwrap().event.phase, Phase::Received);
        freezer.join().unwrap();
    });
    assert_eq!(
        gate.lock()
            .unwrap()
            .invoke(Profile::Child, "r2", Some(Action::Read), Some(2))
            .unwrap()
            .event
            .verdict,
        Verdict::Deny
    );
    assert_eq!(drill::arrivals(&ledger).unwrap().len(), 1);
}

#[test]
fn unsupported_schema_and_policy_revision_preserve_current_spend() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("state");
    let mut gate = Gate::bootstrap(&state, policy(), Sink::default()).unwrap();
    let note = gate
        .invoke(Profile::Parent, "n1", Some(Action::Note), Some(1))
        .unwrap();
    assert_eq!(note.event.verdict, Verdict::Admit);
    let hold = gate
        .invoke(
            Profile::OtherWorkspace,
            "p1",
            Some(Action::Publish),
            Some(1),
        )
        .unwrap();
    gate.approve(hold.review_reference.unwrap(), 1).unwrap();
    drop(gate);

    let path = state.join("state.json");
    let durable = fs::read(&path).unwrap();
    let changed = Policy::parse(EXAMPLE.replace("P1", "P2").as_bytes()).unwrap();
    assert!(Gate::open(&state, changed, Sink::default()).is_err());
    assert_eq!(fs::read(&path).unwrap(), durable);

    let mut unsupported: serde_json::Value = serde_json::from_slice(&durable).unwrap();
    unsupported["schema"] = serde_json::json!(99);
    fs::write(&path, serde_json::to_vec(&unsupported).unwrap()).unwrap();
    assert!(Gate::open(&state, policy(), Sink::default()).is_err());

    // Restore only the exact current bytes captured from the disposable store
    // before introducing an unsupported format. No earlier snapshot is applied.
    fs::write(&path, durable).unwrap();
    let mut gate = Gate::open(&state, policy(), Sink::default()).unwrap();
    assert_eq!(gate.spent("A"), Some(1));
    assert_eq!(
        gate.invoke(
            Profile::OtherWorkspace,
            "p1",
            Some(Action::Publish),
            Some(2)
        )
        .unwrap()
        .event
        .verdict,
        Verdict::Hold
    );
}
