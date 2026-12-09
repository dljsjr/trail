//! Records as a writer makes them: the real drafts' payloads in the operation
//! envelope.

use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_nonce::Nonce;
use trail_op::{
    Author, CanonicalObject, EntityType, OpKind, Operation, OperationData, OrderedRecords, Origin,
    Record, Subject,
};
use trail_payload::{
    Create, FieldName, Relation, encode_create, encode_relation, encode_set_field,
};

pub fn id(seed: u8) -> EntityId {
    OpId::of(&[seed]).into()
}

pub fn created(ty: EntityType, create: Create) -> Record {
    operation(
        ty,
        Subject::Create,
        command(),
        OpKind::Create,
        1,
        encode_create(create).unwrap(),
    )
}

pub fn changed(
    create: &Record,
    lamport: u64,
    (kind, payload): (OpKind, CanonicalObject),
) -> Record {
    operation(
        create.entity_type(),
        Subject::Change(create.entity()),
        command(),
        kind,
        lamport,
        payload,
    )
}

pub fn set(field: FieldName, value: Value) -> (OpKind, CanonicalObject) {
    (OpKind::SetField, encode_set_field(field, value).unwrap())
}

pub fn add(relation: Relation) -> (OpKind, CanonicalObject) {
    (OpKind::AddRelation, encode_relation(relation).unwrap())
}

pub fn remove(relation: Relation) -> (OpKind, CanonicalObject) {
    (OpKind::RemoveRelation, encode_relation(relation).unwrap())
}

pub fn merged(create: &Record, lamport: u64, payload: CanonicalObject) -> Record {
    operation(
        create.entity_type(),
        Subject::Change(create.entity()),
        Origin::Merge,
        OpKind::Conflict,
        lamport,
        payload,
    )
}

pub fn ordered(records: impl IntoIterator<Item = Record>) -> OrderedRecords {
    OrderedRecords::new(records).unwrap()
}

fn command() -> Origin {
    Origin::Command {
        nonce: Nonce::generate().unwrap(),
        author: Author::Identity(id(0)),
    }
}

fn operation(
    ty: EntityType,
    subject: Subject,
    origin: Origin,
    kind: OpKind,
    lamport: u64,
    payload: CanonicalObject,
) -> Record {
    Operation::new(
        ty,
        kind,
        subject,
        origin,
        OperationData {
            lamport: lamport.try_into().unwrap(),
            resolves: Default::default(),
            ts: (lamport * 1000).try_into().unwrap(),
            payload,
        },
    )
    .unwrap()
    .encode()
    .unwrap()
}
