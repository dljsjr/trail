use trail_id::OpId;
use trail_jcs::{canonicalize, parse};
use trail_op::{CanonicalObject, EntityType, OpKind, Operation, Source};
use trail_payload::{Decoded, Error, Payload, decode};

/// A 52-symbol id that is the same for the same `n`.
pub fn id(n: u8) -> String {
    OpId::of(&[n]).to_string()
}

/// An operation of the entity `id(1)`, as `trail-op` shapes it: a `create`
/// has no `entity` member.
pub fn operation(entity_type: EntityType, kind: OpKind, payload: &str) -> Operation {
    let canonical = canonicalize(&parse(payload.as_bytes()).expect("a test payload is JSON"))
        .expect("a test payload is not too deep");
    Operation {
        entity_type,
        entity: (kind != OpKind::Create).then(|| id(1).parse().unwrap()),
        kind,
        lamport: 1,
        resolves: Vec::new(),
        nonce: None,
        ts: 0,
        author: None,
        source: Source::Command,
        meta: None,
        payload: CanonicalObject::from_bytes(&canonical).expect("a test payload is an object"),
    }
}

pub fn decoded(entity_type: EntityType, kind: OpKind, payload: &str) -> Result<Decoded, Error> {
    decode(&operation(entity_type, kind, payload))
}

pub fn payload(entity_type: EntityType, kind: OpKind, payload: &str) -> Payload {
    match decoded(entity_type, kind, payload) {
        Ok(Decoded::Understood(payload)) => payload,
        other => panic!("not decoded: {other:?}"),
    }
}
