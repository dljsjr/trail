use trail_id::OpId;
use trail_jcs::{canonicalize, parse};
use trail_op::{
    Author, CanonicalObject, EntityType, OpKind, Operation, OperationData, Origin, Subject,
};
use trail_payload::{Error, Payload, decode};

/// A 52-symbol id that is the same for the same `n`.
pub fn id(n: u8) -> String {
    OpId::of(&[n]).to_string()
}

/// An operation of the entity `id(1)`, as `trail-op` shapes it: a `create`
/// has no `entity` member.
pub fn operation(entity_type: EntityType, kind: OpKind, payload: &str) -> Operation {
    let canonical = canonicalize(&parse(payload.as_bytes()).expect("a test payload is JSON"))
        .expect("a test payload is not too deep");
    operation_with_payload(
        entity_type,
        kind,
        CanonicalObject::from_bytes(&canonical).expect("a test payload is an object"),
    )
}

pub fn operation_with_payload(
    entity_type: EntityType,
    kind: OpKind,
    payload: CanonicalObject,
) -> Operation {
    let subject = if kind == OpKind::Create {
        Subject::Create
    } else {
        Subject::Change(id(1).parse().unwrap())
    };
    let origin = if kind == OpKind::Resolve {
        Origin::Merge
    } else {
        Origin::Command {
            nonce: "00000000000000000000000000".parse().unwrap(),
            author: Author::Identity(id(9).parse().unwrap()),
        }
    };
    Operation::new(
        entity_type,
        kind,
        subject,
        origin,
        OperationData {
            lamport: trail_op::SpecInt::ONE,
            resolves: Default::default(),
            ts: 0_u64.try_into().unwrap(),
            payload,
        },
    )
    .unwrap()
}

#[track_caller]
pub fn assert_wire_error(result: Result<Payload, Error>, expected: &str) {
    let Err(Error::Json(trail_jcs::Error::Decode(source))) = result else {
        panic!("expected JSON decoding failure, got {result:?}");
    };
    assert!(source.to_string().contains(expected), "{source}");
}

pub fn decoded(entity_type: EntityType, kind: OpKind, payload: &str) -> Result<Payload, Error> {
    decode(&operation(entity_type, kind, payload))
}

pub fn payload(entity_type: EntityType, kind: OpKind, payload: &str) -> Payload {
    match decoded(entity_type, kind, payload) {
        Ok(payload) => payload,
        other => panic!("not decoded: {other:?}"),
    }
}
