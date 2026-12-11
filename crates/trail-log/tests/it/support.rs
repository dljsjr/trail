use trail_id::{EntityId, OpId};
use trail_jcs::{canonicalize, parse};
use trail_nonce::Nonce;
use trail_op::{
    Author, CanonicalObject, EntityType, OpKind, Operation, OperationData, Origin, Record, Subject,
};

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
    let origin = if kind == OpKind::Resolve {
        Origin::Merge
    } else {
        Origin::Command {
            nonce: Nonce::generate().unwrap(),
            author: Author::Identity(entity_id(1)),
        }
    };
    Operation::new(
        EntityType::Task,
        kind,
        entity.map_or(Subject::Create, Subject::Change),
        origin,
        OperationData {
            lamport: (lamport).try_into().unwrap(),
            resolves: Default::default(),
            ts: 1_795_824_000_000_u64.try_into().unwrap(),
            payload: canonical(payload),
        },
    )
    .unwrap()
}

pub fn resolving(operation: Operation, resolves: impl IntoIterator<Item = OpId>) -> Operation {
    Operation::new(
        operation.entity_type(),
        operation.kind().clone(),
        operation.subject(),
        operation.origin().clone(),
        OperationData {
            lamport: operation.lamport(),
            ts: operation.ts,
            resolves: resolves.into_iter().collect(),
            payload: operation.payload().clone(),
        },
    )
    .unwrap()
}

pub fn encode(operation: &Operation) -> Record {
    operation
        .clone()
        .encode()
        .expect("a test operation is valid")
}

pub fn create_payload(title: &str) -> String {
    format!(
        r#"{{"fields":{{"title":"{title}"}},"placement":{{"kind":"TASK","project":"{}"}}}}"#,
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
