use trail_id::{EntityId, OpId};
use trail_jcs::{canonicalize, parse};
use trail_name_grammar::TypeName;
use trail_nonce::Nonce;
use trail_op::{CanonicalObject, EntityType, OpKind, Operation, Record, Source};

/// A 52-symbol id that is the same for the same `n`.
pub fn id(n: u8) -> String {
    OpId::of(&[n]).to_string()
}

pub fn entity_id(n: u8) -> EntityId {
    id(n).parse().unwrap()
}

fn canonical(json: &str) -> CanonicalObject {
    let bytes = canonicalize(&parse(json.as_bytes()).expect("a test payload is JSON")).unwrap();
    CanonicalObject::from_bytes(&bytes).expect("a test payload is an object")
}

/// A valid operation of a task by an author, with a fresh nonce.
pub fn operation(kind: OpKind, entity: Option<EntityId>, lamport: u64, payload: &str) -> Operation {
    Operation {
        entity_type: EntityType::Task,
        kind,
        entity,
        lamport,
        resolves: Vec::new(),
        nonce: Some(Nonce::generate()),
        ts: 1_795_824_000_000,
        author: Some(entity_id(1)),
        source: Source::Command,
        meta: None,
        payload: canonical(payload),
    }
}

pub fn encode(operation: &Operation) -> Record {
    operation.encode().expect("a test operation is valid")
}

pub fn create_payload(title: &str) -> String {
    format!(
        r#"{{"fields":{{"title":"{title}"}},"placement":{{"kind":"TASK","parent":null,"project":"{}"}}}}"#,
        id(2)
    )
}

/// The create of a task at Lamport time 1.
pub fn create() -> Record {
    encode(&operation(OpKind::Create, None, 1, &create_payload("T")))
}

pub fn entity_of(create: &Record) -> EntityId {
    create.id().into()
}

pub fn set_body(entity: EntityId, lamport: u64, body: &str) -> Record {
    encode(&operation(
        OpKind::SetBody,
        Some(entity),
        lamport,
        &format!(r#"{{"body":"{body}"}}"#),
    ))
}

/// The same record with `v` 2: the envelope that this reader keeps unread.
pub fn with_v2(record: &Record) -> Record {
    let text = std::str::from_utf8(record.as_bytes()).unwrap();
    Record::parse(text.replacen(r#""v":1"#, r#""v":2"#, 1).as_bytes()).unwrap()
}

pub fn concurrent_conflict(entity: EntityId, lamport: u64, parent: OpId, base: OpId) -> Record {
    encode(&operation(
        OpKind::Conflict,
        Some(entity),
        lamport,
        &format!(
            r#"{{"kind":"concurrent","metadata":{{"base":"{base}"}},"parents":["{parent}"],"targets":[{{"entity":"{entity}","part":"body"}}]}}"#
        ),
    ))
}

pub fn type_name(name: &str) -> TypeName {
    name.parse().unwrap()
}
