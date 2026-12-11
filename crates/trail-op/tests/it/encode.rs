use trail_id::OpId;
use trail_jcs::Error as JsonError;
use trail_nonce::Nonce;
use trail_op::{
    Author, CanonicalObject, EntityType, Error, OpKind, Operation, OperationData, Origin, Record,
    SpecInt, Subject,
};

use crate::support::{Members, id};

fn sample() -> Operation {
    Record::parse(&Members::task_create().bytes())
        .unwrap()
        .operation()
        .clone()
}

fn data(sample: &Operation) -> OperationData {
    OperationData {
        lamport: sample.lamport(),
        resolves: sample.resolves().iter().copied().collect(),
        ts: sample.ts,
        payload: sample.payload().clone(),
    }
}

#[test]
fn an_operation_uses_a_typed_subject_and_origin() {
    let operation = sample();
    assert_eq!(operation.subject(), Subject::Create);
    assert!(matches!(operation.origin(), Origin::Command { .. }));
}

#[test]
fn encodes_the_canonical_bytes_of_the_envelope() {
    let sample = sample();
    let nonce = Nonce::generate().unwrap();
    let operation = Operation::new(
        EntityType::Task,
        OpKind::Create,
        Subject::Create,
        Origin::Command {
            nonce,
            author: Author::Identity(id(1).parse().unwrap()),
        },
        data(&sample),
    )
    .unwrap();
    let expected = Members::task_create()
        .set("nonce", format!(r#""{nonce}""#))
        .bytes();
    let record = operation.encode().unwrap();
    assert_eq!(record.as_bytes(), expected);
    assert_eq!(record.id(), OpId::of(&expected));
}

#[test]
fn a_checked_merge_change_keeps_the_canonical_operation_bytes() {
    let target = id(3).parse().unwrap();
    let data = || OperationData {
        resolves: [id(7).parse().unwrap()].into(),
        payload: CanonicalObject::from_bytes(br#"{"body":"merged"}"#).unwrap(),
        ..data(&sample())
    };
    let legacy = Operation::new(
        EntityType::Task,
        OpKind::SetBody,
        Subject::Change(target),
        Origin::Merge,
        data(),
    )
    .unwrap()
    .encode()
    .unwrap();
    let record = Operation::merge(
        EntityType::Task,
        target,
        trail_op::ChangeKind::SetBody,
        data(),
    )
    .encode()
    .unwrap();

    assert_eq!(record.as_bytes(), legacy.as_bytes());
    assert_eq!(record.id(), legacy.id());
}

#[test]
fn an_encoded_record_parses_back_to_the_operation() {
    let operation = Operation::new(
        EntityType::Task,
        OpKind::SetBody,
        Subject::Change(id(3).parse().unwrap()),
        Origin::ManualEdit {
            nonce: Nonce::generate().unwrap(),
            author: Author::Identity(id(1).parse().unwrap()),
        },
        OperationData {
            lamport: 5_u64.try_into().unwrap(),
            resolves: [id(7).parse().unwrap()].into(),
            payload: CanonicalObject::from_bytes(br#"{"body":"text"}"#).unwrap(),
            ..data(&sample())
        },
    )
    .unwrap();
    let record = operation.clone().encode().unwrap();
    assert_eq!(record.operation(), &operation);
    assert_eq!(Record::parse(record.as_bytes()).unwrap(), record);
}

#[test]
fn omits_empty_resolves() {
    let record = sample().encode().unwrap();
    let text = std::str::from_utf8(record.as_bytes()).unwrap();
    assert!(!text.contains("resolves"), "{text}");
}

#[test]
fn only_an_identity_create_can_name_itself_as_its_author() {
    let origin = Origin::Command {
        nonce: Nonce::generate().unwrap(),
        author: Author::ThisIdentity,
    };
    for entity_type in [EntityType::Task, EntityType::Project] {
        assert_eq!(
            Operation::new(
                entity_type,
                OpKind::Create,
                Subject::Create,
                origin.clone(),
                data(&sample())
            ),
            Err(Error::MissingMember("author"))
        );
    }
    let entity = id(3).parse().unwrap();
    assert_eq!(
        Operation::new(
            EntityType::Identity,
            OpKind::SetBody,
            Subject::Change(entity),
            origin.clone(),
            data(&sample())
        ),
        Err(Error::MissingMember("author"))
    );
    let identity = Operation::new(
        EntityType::Identity,
        OpKind::Create,
        Subject::Create,
        origin,
        data(&sample()),
    )
    .unwrap();
    let bytes = identity.encode().unwrap();
    assert_eq!(Record::parse(bytes.as_bytes()).unwrap(), bytes);
}

#[test]
fn create_and_change_subjects_cannot_be_swapped() {
    let sample = sample();
    let entity = id(3).parse().unwrap();
    assert_eq!(
        Operation::new(
            EntityType::Task,
            OpKind::Create,
            Subject::Change(entity),
            sample.origin().clone(),
            data(&sample)
        ),
        Err(Error::CreateHasEntity(entity))
    );
    assert_eq!(
        Operation::new(
            EntityType::Task,
            OpKind::SetBody,
            Subject::Create,
            sample.origin().clone(),
            data(&sample)
        ),
        Err(Error::ChangeHasNoEntity(OpKind::SetBody))
    );
}

#[test]
fn a_writer_cannot_construct_a_resolve_without_a_value() {
    let operation = sample();
    let entity = id(3).parse().unwrap();
    let payload =
        format!(r#"{{"parents":[],"targets":[{{"entity":"{entity}","part":"field:title"}}]}}"#);
    let error = Operation::new(
        EntityType::Task,
        OpKind::Resolve,
        Subject::Change(entity),
        operation.origin().clone(),
        OperationData {
            payload: CanonicalObject::from_bytes(payload.as_bytes()).unwrap(),
            ..data(&operation)
        },
    )
    .unwrap_err();

    assert_eq!(error, Error::ResolveRequiresMerge);
    assert_eq!(
        error.to_string(),
        "Only a merge can close a conflict without setting a value"
    );
}

#[test]
fn counters_hold_only_positive_i_json_integers() {
    for value in [1, SpecInt::MAX] {
        assert_eq!(SpecInt::try_from(value).unwrap().get(), value);
    }
    for value in [0, SpecInt::MAX + 1, u64::MAX] {
        assert!(SpecInt::try_from(value).is_err());
    }
}

#[test]
fn refuses_a_payload_that_makes_the_record_too_deep() {
    let nested = |arrays: usize| format!(r#"{{"x":{}{}}}"#, "[".repeat(arrays), "]".repeat(arrays));
    let with_payload_depth = |arrays: usize| {
        let operation = sample();
        Operation::new(
            operation.entity_type(),
            operation.kind().clone(),
            operation.subject(),
            operation.origin().clone(),
            OperationData {
                payload: CanonicalObject::from_bytes(nested(arrays).as_bytes()).unwrap(),
                ..data(&operation)
            },
        )
        .unwrap()
    };
    assert!(with_payload_depth(126).encode().is_ok());
    assert_eq!(
        with_payload_depth(127).encode().unwrap_err(),
        Error::Json(JsonError::TooDeep)
    );
}
