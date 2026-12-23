pub mod benchmark;
pub mod controls;
pub mod drill;
pub mod mcp;
pub mod simulation;
pub mod timeline;
mod timing;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub const EXAMPLE: &str = include_str!("../fixtures/policy.json");
pub const CATALOG: &str = include_str!("../fixtures/catalog.json");

pub fn catalog_digest() -> String {
    format!("{:x}", Sha256::digest(CATALOG.as_bytes()))
}
const STATE_LIMIT: u64 = 8 * 1024 * 1024;
const MAX_EVENTS: usize = 8192;

pub fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err("file size limit".into());
    }
    Ok(bytes)
}

pub fn identifier(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 48
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Label {
    #[default]
    Public,
    Internal,
    Restricted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Read,
    Restricted,
    Note,
    Publish,
    ReleaseMarker,
}

impl Action {
    fn rule_id(self) -> &'static str {
        match self {
            Self::Read => "registered.read",
            Self::Restricted => "registered.restricted",
            Self::Note => "registered.note",
            Self::Publish => "registered.publish",
            Self::ReleaseMarker => "registered.release_marker",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "read" => Some(Self::Read),
            "restricted" => Some(Self::Restricted),
            "note" => Some(Self::Note),
            "publish" => Some(Self::Publish),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    cost: u32,
    label: Label,
    clearance: Label,
    review: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    schema: u32,
    revision: String,
    default: Verdict,
    root_limit: u32,
    zone_limit: u32,
    read: Rule,
    restricted: Rule,
    note: Rule,
    publish: Rule,
    release_marker: Rule,
}

impl Policy {
    pub fn parse(input: &[u8]) -> Result<Self> {
        if input.len() > 16384 {
            return Err("policy size limit".into());
        }
        let policy: Self = serde_json::from_slice(input)?;
        if policy.schema != 1
            || !identifier(&policy.revision)
            || policy.default != Verdict::Deny
            || policy.root_limit > 10000
            || policy.zone_limit > 10000
            || [
                policy.read,
                policy.restricted,
                policy.note,
                policy.publish,
                policy.release_marker,
            ]
            .iter()
            .any(|rule| rule.cost > 10000)
            || policy.restricted.label != Label::Restricted
            || policy.publish.clearance != Label::Public
            || !policy.publish.review
            || !policy.release_marker.review
            || policy.release_marker.cost == 0
            || policy.note.cost == 0
            || policy.publish.cost == 0
        {
            return Err("invalid policy profile".into());
        }
        Ok(policy)
    }

    fn rule(&self, action: Action) -> Rule {
        match action {
            Action::Read => self.read,
            Action::Restricted => self.restricted,
            Action::Note => self.note,
            Action::Publish => self.publish,
            Action::ReleaseMarker => self.release_marker,
        }
    }

    pub fn digest(&self) -> String {
        format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(self).expect("serializable policy"))
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Verdict {
    Admit,
    Hold,
    Deny,
    Indeterminate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Phase {
    Withheld,
    HandoffStarted,
    Received,
    EffectConfirmed,
    Failed,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Reason {
    Authorized,
    FreezeActive,
    ActionNotRegistered,
    ParentRestriction,
    LabelLimit,
    Quota,
    ReviewRequired,
    InvalidId,
    ConflictingId,
    ClockUnavailable,
    ReleaseIdentityMismatch,
    ProvenanceUnknown,
    ProvenanceStale,
    ProvenanceRevoked,
}

#[derive(Clone, Copy)]
pub struct Facts {
    pub frozen: bool,
    pub permitted: bool,
    pub label: Label,
    pub root_spent: u32,
    pub zone_spent: u32,
    pub reviewed: bool,
}

pub fn decide(policy: &Policy, action: Option<Action>, facts: Facts) -> (Verdict, Reason) {
    use Reason::*;
    use Verdict::*;
    if facts.frozen {
        return (Deny, FreezeActive);
    }
    let Some(action) = action else {
        return (Deny, ActionNotRegistered);
    };
    if !facts.permitted {
        return (Deny, ParentRestriction);
    }
    let rule = policy.rule(action);
    if facts.label.max(rule.label) > rule.clearance {
        return (Deny, LabelLimit);
    }
    if facts
        .root_spent
        .checked_add(rule.cost)
        .is_none_or(|n| n > policy.root_limit)
        || facts
            .zone_spent
            .checked_add(rule.cost)
            .is_none_or(|n| n > policy.zone_limit)
    {
        return (Deny, Quota);
    }
    if rule.review && !facts.reviewed {
        return (Hold, ReviewRequired);
    }
    (Admit, Authorized)
}

#[derive(Clone, Copy, Debug)]
pub enum Profile {
    Parent,
    Child,
    OtherWorkspace,
    SecondRoot,
}

impl Profile {
    fn binding(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Parent => ("A", "A1", "a"),
            Self::Child => ("A", "A1", "c"),
            Self::OtherWorkspace => ("B", "B1", "b"),
            Self::SecondRoot => ("A", "A2", "d"),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub schema: u32,
    pub sequence: usize,
    pub operation: String,
    pub scope: String,
    pub root: String,
    pub mode: String,
    pub revision: String,
    pub generation: u64,
    pub catalog_digest: String,
    pub rule_id: String,
    pub capability: Option<Action>,
    pub verdict: Verdict,
    pub reason: Reason,
    pub phase: Phase,
    pub receiver_evidence: ReceiverEvidence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReceiverEvidence {
    None,
    ArrivalAcknowledged,
    EffectAcknowledged,
}

#[derive(Clone, Debug, Serialize)]
pub struct Outcome {
    pub duplicate: bool,
    pub review_reference: Option<usize>,
    pub event: Event,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Root {
    spent: u32,
    label: Label,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Zone {
    spent: u32,
    frozen: bool,
    incident: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Hold {
    principal: String,
    action: Action,
    sequence: usize,
    expires: u64,
    approved: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Delivery {
    principal: String,
    index: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Change {
    pub scope: String,
    pub operation: String,
    pub generation: u64,
    pub operator: String,
    pub after_sequence: usize,
    pub trusted_time: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    schema: u32,
    digest: String,
    catalog_digest: String,
    generation: u64,
    global: bool,
    zones: BTreeMap<String, Zone>,
    roots: BTreeMap<String, Root>,
    events: Vec<Event>,
    changes: Vec<Change>,
    #[serde(with = "key_map")]
    holds: BTreeMap<(String, String, String), Hold>,
    #[serde(with = "key_map")]
    deliveries: BTreeMap<(String, String, String), Delivery>,
}

// Composite operation keys are encoded as fixed-field arrays rather than JSON object names.
mod key_map {
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
    use std::collections::BTreeMap;
    type Key = (String, String, String);

    pub fn serialize<S: Serializer, T: Serialize>(
        map: &BTreeMap<Key, T>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        map.iter().collect::<Vec<_>>().serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
        d: D,
    ) -> Result<BTreeMap<Key, T>, D::Error> {
        let mut map = BTreeMap::new();
        for (key, item) in Vec::<(Key, T)>::deserialize(d)? {
            if map.insert(key, item).is_some() {
                return Err(D::Error::custom("duplicate state key"));
            }
        }
        Ok(map)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arrival {
    pub sequence: usize,
    pub scope: String,
    pub operation: String,
    pub action: Action,
}

#[derive(Clone, Copy)]
pub enum Acknowledgement {
    Received,
    EffectConfirmed,
}

/// The trusted host supplies a bounded local receiver at startup. This method is
/// called under the admission barrier. Implementations must never wait on remote work.
pub trait Receiver {
    fn start(&mut self, arrival: &Arrival) -> Result<Acknowledgement>;
}

pub struct Ledger {
    file: File,
}

impl Ledger {
    pub fn create(path: &Path) -> Result<Self> {
        let file = OpenOptions::new()
            .append(true)
            .create_new(true)
            .open(path)?;
        file.sync_all()?;
        File::open(path.parent().ok_or("ledger parent missing")?)?.sync_all()?;
        Ok(Self { file })
    }

    pub fn open(path: &Path) -> Result<Self> {
        Ok(Self {
            file: OpenOptions::new().append(true).open(path)?,
        })
    }
}
impl Receiver for Ledger {
    fn start(&mut self, arrival: &Arrival) -> Result<Acknowledgement> {
        let mut line = serde_json::to_vec(arrival)?;
        line.push(b'\n');
        timing::measure("receiver_write", || self.file.write_all(&line))?;
        timing::measure("receiver_sync", || self.file.sync_all())?;
        Ok(Acknowledgement::Received)
    }
}

pub struct Gate<R> {
    dir: PathBuf,
    _lock: File,
    policy: Policy,
    state: State,
    receiver: R,
    healthy: bool,
}

fn ownership(dir: &Path) -> Result<File> {
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .open(dir.join("owner.lock"))?;
    timing::measure("owner_lock_attempt", || lock.try_lock())?;
    Ok(lock)
}

fn store(dir: &Path, state: &State) -> Result<()> {
    let bytes = timing::measure("snapshot_serialize", || serde_json::to_vec(state))?;
    if bytes.len() as u64 > STATE_LIMIT {
        return Err("state capacity exhausted".into());
    }
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(dir.join("next.json"))?;
    timing::measure("snapshot_write", || file.write_all(&bytes))?;
    timing::measure("snapshot_file_sync", || file.sync_all())?;
    timing::measure("snapshot_replace", || {
        fs::rename(dir.join("next.json"), dir.join("state.json"))
    })?;
    timing::measure("snapshot_directory_sync", || File::open(dir)?.sync_all())?;
    Ok(())
}

impl<R: Receiver> Gate<R> {
    pub fn bootstrap(dir: &Path, policy: Policy, receiver: R) -> Result<Self> {
        fs::create_dir(dir)?;
        File::create_new(dir.join("owner.lock"))?.sync_all()?;
        let lock = ownership(dir)?;
        let state = State {
            schema: 1,
            digest: policy.digest(),
            catalog_digest: catalog_digest(),
            generation: 0,
            global: false,
            zones: ["A", "B"]
                .into_iter()
                .map(|id| (id.to_owned(), Zone::default()))
                .collect(),
            roots: ["A1", "A2", "B1"]
                .into_iter()
                .map(|id| (id.to_owned(), Root::default()))
                .collect(),
            events: vec![],
            changes: vec![],
            holds: BTreeMap::new(),
            deliveries: BTreeMap::new(),
        };
        store(dir, &state)?;
        Ok(Self {
            dir: dir.into(),
            _lock: lock,
            policy,
            state,
            receiver,
            healthy: true,
        })
    }

    pub fn open(dir: &Path, policy: Policy, receiver: R) -> Result<Self> {
        let lock = ownership(dir)?;
        let mut state: State =
            serde_json::from_slice(&read_bounded(&dir.join("state.json"), STATE_LIMIT)?)?;
        if state.schema != 1
            || state.digest != policy.digest()
            || state.catalog_digest != catalog_digest()
            || state.zones.keys().map(String::as_str).ne(["A", "B"])
            || state
                .roots
                .keys()
                .map(String::as_str)
                .ne(["A1", "A2", "B1"])
            || state
                .events
                .iter()
                .enumerate()
                .any(|(i, e)| e.sequence != i + 1)
            || state.deliveries.values().any(|i| {
                state
                    .events
                    .get(i.index)
                    .is_none_or(|e| e.verdict != Verdict::Admit)
            })
        {
            return Err("state or policy mismatch".into());
        }
        let mut changed = !state.holds.is_empty();
        state.holds.clear();
        for event in &mut state.events {
            if event.phase == Phase::HandoffStarted {
                event.phase = Phase::Unknown;
                changed = true;
            }
        }
        if changed {
            store(dir, &state)?;
        }
        Ok(Self {
            dir: dir.into(),
            _lock: lock,
            policy,
            state,
            receiver,
            healthy: true,
        })
    }

    fn ensure_healthy(&self) -> Result<()> {
        if self.healthy {
            Ok(())
        } else {
            Err("state unavailable; audit gap possible".into())
        }
    }

    fn commit(&mut self, next: State) -> Result<()> {
        if let Err(err) = store(&self.dir, &next) {
            self.healthy = false;
            return Err(format!("state unavailable; audit gap possible: {err}").into());
        }
        self.state = next;
        Ok(())
    }

    pub fn approve(&mut self, sequence: usize, now: u64) -> Result<()> {
        self.ensure_healthy()?;
        let mut next = self.state.clone();
        let hold = next
            .holds
            .values_mut()
            .find(|h| h.sequence == sequence)
            .ok_or("review not current")?;
        if hold.approved || now >= hold.expires {
            return Err("review no longer eligible".into());
        }
        hold.approved = true;
        self.commit(next)
    }

    pub fn contain(&mut self, scope: &str, freeze: bool) -> Result<()> {
        self.ensure_healthy()?;
        if self.state.changes.len() >= MAX_EVENTS {
            return Err("control audit capacity exhausted".into());
        }
        let mut next = self.state.clone();
        next.generation = next
            .generation
            .checked_add(1)
            .ok_or("generation exhausted")?;
        if scope == "all" {
            next.global = freeze;
            next.holds.clear();
        } else {
            next.zones.get_mut(scope).ok_or("unknown scope")?.frozen = freeze;
            next.holds.retain(|(zone, _, _), _| zone != scope);
        }
        next.changes.push(Change {
            scope: scope.into(),
            operation: if freeze { "freeze" } else { "release" }.into(),
            generation: next.generation,
            operator: "local-operator".into(),
            after_sequence: next.events.len(),
            trusted_time: mcp::now(),
        });
        self.commit(next)
    }

    /// The application supplies this only from its trusted operator path.
    pub fn incident(&mut self, scope: &str, change: Incident) -> Result<()> {
        self.ensure_healthy()?;
        if self.state.changes.len() >= MAX_EVENTS {
            return Err("control audit capacity exhausted".into());
        }
        let mut next = self.state.clone();
        let zone = next.zones.get_mut(scope).ok_or("unknown incident scope")?;
        if change != Incident::AlertOnly {
            zone.incident = change == Incident::Latch;
            next.generation = next
                .generation
                .checked_add(1)
                .ok_or("generation exhausted")?;
            next.holds.retain(|(zone, _, _), _| zone != scope);
        }
        next.changes.push(Change {
            scope: scope.into(),
            operation: match change {
                Incident::AlertOnly => "incident_alert_only",
                Incident::Latch => "incident_latched",
                Incident::Clear => "incident_cleared",
            }
            .into(),
            generation: next.generation,
            operator: "local-operator".into(),
            after_sequence: next.events.len(),
            trusted_time: mcp::now(),
        });
        self.commit(next)
    }

    pub fn invoke(
        &mut self,
        profile: Profile,
        operation: &str,
        action: Option<Action>,
        now: Option<u64>,
    ) -> Result<Outcome> {
        let release_block = (action == Some(Action::ReleaseMarker))
            .then_some((Verdict::Deny, Reason::ReleaseIdentityMismatch));
        self.invoke_checked(profile, operation, action, now, release_block)
    }

    pub fn request_release(
        &mut self,
        profile: Profile,
        operation: &str,
        request: ReleaseRequest<'_>,
        verifier: &impl ProvenanceVerifier,
        now: Option<u64>,
    ) -> Result<Outcome> {
        self.ensure_healthy()?;
        let block = if request != ReleaseRequest::FIXTURE {
            Some((Verdict::Deny, Reason::ReleaseIdentityMismatch))
        } else if let Some(now) = now {
            match verifier.attest(request) {
                Provenance::Valid {
                    verified_at,
                    expires_at,
                } if verified_at <= now && now < expires_at => None,
                Provenance::Valid { .. } => Some((Verdict::Deny, Reason::ProvenanceStale)),
                Provenance::Revoked => Some((Verdict::Deny, Reason::ProvenanceRevoked)),
                Provenance::Unknown => Some((Verdict::Indeterminate, Reason::ProvenanceUnknown)),
            }
        } else {
            Some((Verdict::Indeterminate, Reason::ClockUnavailable))
        };
        self.invoke_checked(profile, operation, Some(Action::ReleaseMarker), now, block)
    }

    fn invoke_checked(
        &mut self,
        profile: Profile,
        operation: &str,
        action: Option<Action>,
        now: Option<u64>,
        release_block: Option<(Verdict, Reason)>,
    ) -> Result<Outcome> {
        self.ensure_healthy()?;
        let (scope, root, principal) = profile.binding();
        let key = (scope.to_owned(), root.to_owned(), operation.to_owned());
        let zone = &self.state.zones[scope];
        let root_state = &self.state.roots[root];
        let hold = self.state.holds.get(&key);
        let eligible_time = now.filter(|t| t.checked_add(120).is_some());
        let mut decision = timing::measure("policy_evaluate", || {
            decide(
                &self.policy,
                action,
                Facts {
                    frozen: self.state.global || zone.frozen || zone.incident,
                    permitted: !matches!(
                        (profile, action),
                        (Profile::SecondRoot, Some(Action::Publish))
                            | (
                                Profile::Child | Profile::SecondRoot,
                                Some(Action::ReleaseMarker)
                            )
                    ),
                    label: root_state.label,
                    root_spent: root_state.spent,
                    zone_spent: zone.spent,
                    reviewed: hold.is_some_and(|h| {
                        h.principal == principal
                            && Some(h.action) == action
                            && h.approved
                            && eligible_time.is_some_and(|t| t < h.expires)
                    }),
                },
            )
        });
        if let Some(block) = release_block
            && decision.1 != Reason::FreezeActive
        {
            decision = block;
        }
        if !identifier(operation) {
            decision = (Verdict::Indeterminate, Reason::InvalidId);
        } else if let Some(delivery) = self.state.deliveries.get(&key) {
            let event = &self.state.events[delivery.index];
            if delivery.principal == principal
                && event.capability == action
                && release_block.is_none()
            {
                return Ok(Outcome {
                    duplicate: true,
                    review_reference: None,
                    event: event.clone(),
                });
            }
            decision = (Verdict::Deny, Reason::ConflictingId);
        } else if hold.is_some_and(|h| h.principal != principal || Some(h.action) != action) {
            decision = (Verdict::Deny, Reason::ConflictingId);
        } else if decision.0 == Verdict::Hold && eligible_time.is_none() {
            decision = (Verdict::Indeterminate, Reason::ClockUnavailable);
        }
        if self.state.events.len() >= MAX_EVENTS {
            return Err("audit capacity exhausted; request withheld".into());
        }
        let mut next = self.state.clone();
        let event = Event {
            schema: 1,
            sequence: next.events.len() + 1,
            operation: if identifier(operation) {
                operation.into()
            } else {
                "invalid".into()
            },
            scope: scope.into(),
            root: root.into(),
            mode: "enforce".into(),
            revision: self.policy.revision.clone(),
            generation: next.generation,
            catalog_digest: next.catalog_digest.clone(),
            rule_id: action
                .map(Action::rule_id)
                .unwrap_or("registered.default")
                .into(),
            capability: action,
            verdict: decision.0,
            reason: decision.1,
            phase: if decision.0 == Verdict::Admit {
                Phase::HandoffStarted
            } else {
                Phase::Withheld
            },
            receiver_evidence: ReceiverEvidence::None,
        };
        if event.verdict == Verdict::Hold {
            let now = eligible_time.expect("review requires a clock");
            if hold.is_none_or(|h| now >= h.expires) {
                next.holds.insert(
                    key.clone(),
                    Hold {
                        principal: principal.into(),
                        action: action.expect("hold requires an action"),
                        sequence: event.sequence,
                        expires: now + 120,
                        approved: false,
                    },
                );
            }
        }
        if event.verdict != Verdict::Admit {
            let review_reference = if event.verdict == Verdict::Hold {
                next.holds.get(&key).map(|hold| hold.sequence)
            } else {
                None
            };
            next.events.push(event.clone());
            self.commit(next)?;
            return Ok(Outcome {
                duplicate: false,
                review_reference,
                event,
            });
        }

        // The exclusive owner and mutable borrow span reservation and local start.
        // No containment change can interleave here.
        let action = action.expect("admit requires an action");
        let rule = self.policy.rule(action);
        let root_state = next.roots.get_mut(root).expect("enrolled root");
        root_state.label = root_state.label.max(rule.label);
        root_state.spent = root_state
            .spent
            .checked_add(rule.cost)
            .ok_or("root overflow")?;
        let zone = next.zones.get_mut(scope).expect("enrolled zone");
        zone.spent = zone.spent.checked_add(rule.cost).ok_or("zone overflow")?;
        next.holds.remove(&key);
        next.deliveries.insert(
            key,
            Delivery {
                principal: principal.into(),
                index: next.events.len(),
            },
        );
        next.events.push(event.clone());
        timing::measure("admission_commit", || self.commit(next))?;

        let phase = match timing::measure("receiver_persist", || {
            self.receiver.start(&Arrival {
                sequence: event.sequence,
                scope: scope.into(),
                operation: operation.into(),
                action,
            })
        }) {
            Ok(Acknowledgement::Received) => Phase::Received,
            Ok(Acknowledgement::EffectConfirmed) => Phase::EffectConfirmed,
            Err(_) => Phase::Unknown,
        };
        let mut next = self.state.clone();
        let final_record = next.events.last_mut().expect("committed handoff");
        final_record.phase = phase;
        final_record.receiver_evidence = match phase {
            Phase::Received => ReceiverEvidence::ArrivalAcknowledged,
            Phase::EffectConfirmed => ReceiverEvidence::EffectAcknowledged,
            _ => ReceiverEvidence::None,
        };
        timing::measure("receipt_commit", || self.commit(next))?;
        Ok(Outcome {
            duplicate: false,
            review_reference: None,
            event: self.state.events.last().expect("final event").clone(),
        })
    }

    pub fn events(&self) -> &[Event] {
        &self.state.events
    }
    pub fn changes(&self) -> &[Change] {
        &self.state.changes
    }
    pub fn spent(&self, scope: &str) -> Option<u32> {
        self.state.zones.get(scope).map(|zone| zone.spent)
    }
    pub fn status(&self) -> serde_json::Value {
        serde_json::json!({
            "schema":1, "scope":"all", "mode":"enforce", "healthy":self.healthy,
            "policy_digest":self.state.digest, "revision":self.policy.revision,
            "generation":self.state.generation,
            "catalog_digest":self.state.catalog_digest,
            "last_trusted_containment_change":self.state.changes.last().and_then(|v|v.trusted_time), "global_frozen":self.state.global,
            "zones":self.state.zones, "roots":self.state.roots,
            "withheld":self.state.events.iter().filter(|e| e.phase == Phase::Withheld).count(),
            "outstanding_reviews":self.state.holds.len(),
            "handoffs":self.state.deliveries.len(),
            "confirmed_effects":self.state.events.iter().filter(|e| e.phase == Phase::EffectConfirmed).count(),
            "unknown":self.state.events.iter().filter(|e| matches!(e.phase,Phase::Unknown | Phase::HandoffStarted)).count(),
            "coverage":{"registered":5,"stdio_demo":4,"host_demo":5,"external":"UNVERIFIED"}
        })
    }
}

impl Reason {
    pub fn guidance(self) -> (&'static str, &'static str) {
        use Reason::*;
        match self {
            Authorized => (
                "platform_owner",
                "Check the receiver evidence for arrival or effect confirmation.",
            ),
            FreezeActive => (
                "incident_operator",
                "Inspect containment status and the scope's handoff history.",
            ),
            ActionNotRegistered => (
                "catalog_owner",
                "Review the registered route and its positive and negative tests.",
            ),
            ParentRestriction => (
                "platform_owner",
                "Inspect the enrolled delegation permissions.",
            ),
            LabelLimit => (
                "data_owner",
                "Review source classification and approved destination clearance.",
            ),
            Quota => (
                "policy_owner",
                "Inspect the committed root and workspace allowance.",
            ),
            ReviewRequired => (
                "incident_operator",
                "Inspect the active immutable review reference.",
            ),
            InvalidId | ConflictingId => (
                "platform_owner",
                "Check the operation reference and original action.",
            ),
            ReleaseIdentityMismatch => (
                "registry_owner",
                "Check the approved immutable release tuple.",
            ),
            ProvenanceUnknown | ProvenanceStale | ProvenanceRevoked => {
                ("verifier_owner", "Check the trusted release attestation.")
            }
            ClockUnavailable => (
                "platform_owner",
                "Restore a trusted clock before processing time-bound reviews.",
            ),
        }
    }
}

/// The host-owned release catalog contains one immutable synthetic tuple.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ReleaseRequest<'a> {
    pub artifact: &'a str,
    pub origin: &'a str,
    pub version: &'a str,
    pub environment: &'a str,
}
impl ReleaseRequest<'static> {
    pub const FIXTURE: Self = Self {
        artifact: "artifact-demo-v1",
        origin: "registry-demo",
        version: "1.0.0",
        environment: "staging-demo",
    };
}
pub enum Provenance {
    Valid { verified_at: u64, expires_at: u64 },
    Revoked,
    Unknown,
}
/// Trusted application configuration supplies this verifier and its clock contract.
pub trait ProvenanceVerifier {
    fn attest(&self, request: ReleaseRequest<'_>) -> Provenance;
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Incident {
    AlertOnly,
    Latch,
    Clear,
}
