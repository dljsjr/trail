//! A log built operation by operation, each with the operations that its
//! writer had seen: the causality that the operation index would answer.

use std::collections::{BTreeSet, HashMap, HashSet};

use trail_conflict_detect::{Error, detect};
use trail_id::{EntityId, OpId};
use trail_jcs::{canonicalize, parse};
use trail_log::Log;
use trail_nonce::Nonce;
use trail_op::{CanonicalObject, EntityType, Form, OpKind, Operation, Record, Source};
use trail_opindex::{Causality, NotIntroduced};
use trail_payload::{Conflict, ConflictKind, Decoded, Payload, decode};

/// A 52-symbol id that is the same for the same `n`.
pub fn id(n: u8) -> String {
    OpId::of(&[n]).to_string()
}

/// Each operation's causal past.
#[derive(Default)]
pub struct Past(pub HashMap<OpId, HashSet<OpId>>);

impl Causality for Past {
    fn precedes(&self, a: &Record, b: &Record) -> Result<bool, NotIntroduced> {
        let past = |record: &Record| self.0.get(&record.id()).ok_or(NotIntroduced(record.id()));
        past(a)?;
        Ok(past(b)?.contains(&a.id()))
    }
}

pub struct Scene {
    pub past: Past,
    pub records: Vec<Record>,
    pub create: OpId,
}

impl Scene {
    /// A task with the title `T` and the status `todo`.
    pub fn new() -> Self {
        let create = record(
            None,
            OpKind::Create,
            1,
            &format!(
                r#"{{"fields":{{"title":"T","status":"todo"}},"placement":{{"kind":"TASK","parent":null,"project":"{}"}}}}"#,
                id(1)
            ),
        );
        let mut scene = Scene {
            past: Past::default(),
            records: Vec::new(),
            create: create.id(),
        };
        scene.add(create, &[]);
        scene
    }

    pub fn entity(&self) -> EntityId {
        self.create.into()
    }

    /// An operation that a writer wrote after it saw the create and `saw`.
    pub fn write(&mut self, lamport: u64, kind: OpKind, payload: &str, saw: &[OpId]) -> OpId {
        let record = record(Some(self.entity()), kind, lamport, payload);
        self.add(record, saw)
    }

    pub fn status(&mut self, lamport: u64, value: &str, saw: &[OpId]) -> OpId {
        let payload = format!(r#"{{"field":"status","value":{value}}}"#);
        self.write(lamport, OpKind::SetField, &payload, saw)
    }

    /// Adds `record`, written after its writer saw the create, `saw`, and
    /// all that they had seen.
    pub fn add(&mut self, record: Record, saw: &[OpId]) -> OpId {
        let id = record.id();
        let mut past = HashSet::new();
        let create = (id != self.create).then_some(self.create);
        for &seen in saw.iter().chain(create.iter()) {
            past.insert(seen);
            past.extend(self.past.0[&seen].iter().copied());
        }
        self.past.0.insert(id, past);
        self.records.push(record);
        id
    }

    /// A conflict of a kind that no merge makes, on the status.
    pub fn review_conflict(&mut self, lamport: u64, saw: &[OpId]) -> OpId {
        let payload = format!(
            r#"{{"kind":"review","parents":["{}"],"targets":[{{"entity":"{}","part":"field:status"}}],"metadata":{{}}}}"#,
            self.create,
            self.entity()
        );
        self.write(lamport, OpKind::Conflict, &payload, saw)
    }

    /// A status write by a later revision of the format.
    pub fn newer(&mut self, lamport: u64, saw: &[OpId]) -> OpId {
        let known = record(
            Some(self.entity()),
            OpKind::SetField,
            lamport,
            r#"{"field":"status","value":"newer"}"#,
        );
        let bytes = String::from_utf8(known.as_bytes().to_vec()).unwrap();
        let bytes = bytes.replace(r#""v":1}"#, r#""v":2}"#);
        self.add(Record::parse(bytes.as_bytes()).unwrap(), saw)
    }

    /// A resolve that a writer wrote to close `conflicts`.
    pub fn resolve(
        &mut self,
        lamport: u64,
        payload: &str,
        conflicts: &[OpId],
        saw: &[OpId],
    ) -> OpId {
        let mut operation = operation(Some(self.entity()), OpKind::Resolve, lamport, payload);
        operation.resolves = sorted(conflicts);
        self.add(operation.encode().unwrap(), saw)
    }

    pub fn log(&self) -> Log {
        Log::new(&"task".parse().unwrap(), self.records.clone()).unwrap()
    }

    /// What a merge appends when one side added `ours` and the other
    /// `theirs`.
    pub fn merge(&self, ours: &[OpId], theirs: &[OpId]) -> Result<Vec<Record>, Error> {
        let side = |ids: &[OpId]| ids.iter().copied().collect::<BTreeSet<_>>();
        detect(&self.log(), [&side(ours), &side(theirs)], &self.past)
    }
}

/// A command's operation, written `lamport` seconds after the epoch.
pub fn operation(entity: Option<EntityId>, kind: OpKind, lamport: u64, payload: &str) -> Operation {
    let bytes = canonicalize(&parse(payload.as_bytes()).unwrap()).unwrap();
    Operation {
        entity_type: EntityType::Task,
        kind,
        entity,
        lamport,
        resolves: Vec::new(),
        nonce: Some(Nonce::generate()),
        ts: lamport * 1000,
        author: Some(id(2).parse().unwrap()),
        source: Source::Command,
        meta: None,
        payload: CanonicalObject::from_bytes(&bytes).unwrap(),
    }
}

pub fn record(entity: Option<EntityId>, kind: OpKind, lamport: u64, payload: &str) -> Record {
    operation(entity, kind, lamport, payload).encode().unwrap()
}

/// The parents and the base of the one concurrent conflict in `appended`.
pub fn conflict_of(appended: &[Record]) -> (Vec<OpId>, OpId) {
    let payloads: Vec<Payload> = appended.iter().map(payload).collect();
    match payloads.as_slice() {
        [
            Payload::Conflict(Conflict {
                kind: ConflictKind::Concurrent { base },
                parents,
                ..
            }),
        ] => (parents.clone(), *base),
        other => panic!("not one concurrent conflict: {other:?}"),
    }
}

pub fn payload(record: &Record) -> Payload {
    let Form::Understood(operation) = record.form() else {
        panic!("a merge writes what it understands");
    };
    match decode(operation).unwrap() {
        Decoded::Understood(payload) => payload,
        Decoded::NotUnderstood => panic!("a merge writes what it understands"),
    }
}

pub fn sorted(ids: &[OpId]) -> Vec<OpId> {
    let mut ids = ids.to_vec();
    ids.sort();
    ids
}
