use aegissec_gate::*;

struct Verifier(u8);
impl ProvenanceVerifier for Verifier {
    fn attest(&self, _: ReleaseRequest<'_>) -> Provenance {
        match self.0 {
            0 => Provenance::Valid {
                verified_at: 0,
                expires_at: 20,
            },
            1 => Provenance::Valid {
                verified_at: 0,
                expires_at: 1,
            },
            2 => Provenance::Revoked,
            _ => Provenance::Unknown,
        }
    }
}

#[test]
fn release_markers_require_trusted_matching_provenance_and_review() {
    let dir = tempfile::tempdir().unwrap();
    let ledger = dir.path().join("receiver.jsonl");
    let mut gate = Gate::bootstrap(
        &dir.path().join("gate"),
        Policy::parse(EXAMPLE.as_bytes()).unwrap(),
        Ledger::create(&ledger).unwrap(),
    )
    .unwrap();
    let binding = Profile::Parent;
    let fixture = ReleaseRequest::FIXTURE;
    let hold = gate
        .request_release(binding, "match", fixture, &Verifier(0), Some(2))
        .unwrap();
    assert_eq!(hold.event.verdict, Verdict::Hold);
    gate.approve(hold.event.sequence, 2).unwrap();
    assert_eq!(
        gate.request_release(binding, "match", fixture, &Verifier(1), Some(2))
            .unwrap()
            .event
            .reason,
        Reason::ProvenanceStale
    );
    assert_eq!(
        gate.request_release(binding, "match", fixture, &Verifier(2), Some(2))
            .unwrap()
            .event
            .reason,
        Reason::ProvenanceRevoked
    );
    assert_eq!(
        gate.request_release(binding, "match", fixture, &Verifier(3), Some(2))
            .unwrap()
            .event
            .verdict,
        Verdict::Indeterminate
    );
    let different = ReleaseRequest {
        environment: "other-demo",
        ..fixture
    };
    assert_eq!(
        gate.request_release(binding, "match", different, &Verifier(0), Some(2))
            .unwrap()
            .event
            .reason,
        Reason::ReleaseIdentityMismatch
    );
    assert_eq!(
        gate.invoke(binding, "bypass", Some(Action::ReleaseMarker), Some(2))
            .unwrap()
            .event
            .verdict,
        Verdict::Deny
    );
    assert!(drill::arrivals(&ledger).unwrap().is_empty());
    assert_eq!(
        gate.request_release(binding, "match", fixture, &Verifier(0), Some(2))
            .unwrap()
            .event
            .verdict,
        Verdict::Admit
    );
    assert_eq!(drill::arrivals(&ledger).unwrap().len(), 1);
}
