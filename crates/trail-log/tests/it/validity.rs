use trail_log::{Error, Log};
use trail_op::{EntityType, OpKind};

use crate::support::{
    create, create_payload, encode, entity_id, entity_of, id, operation, set_body,
};

#[test]
fn an_empty_log_is_rejected() {
    assert_eq!(Log::new(EntityType::Task, []), Err(Error::Empty));
}

#[test]
fn a_log_whose_first_operation_is_not_a_create_is_rejected() {
    let create = create();
    let first = set_body(entity_of(&create), 1, "a");
    let second = set_body(entity_of(&create), 2, "b");
    assert_eq!(
        Log::new(EntityType::Task, [first.clone(), second]),
        Err(Error::FirstNotCreate(first.id()))
    );
}

#[test]
fn a_create_after_the_first_operation_is_rejected() {
    let create = create();
    let other = encode(&operation(OpKind::Create, None, 2, &create_payload("U")));
    assert_eq!(
        Log::new(EntityType::Task, [create, other.clone()]),
        Err(Error::SecondCreate(other.id()))
    );
}

#[test]
fn an_operation_of_another_entity_is_rejected() {
    let create = create();
    let stray = set_body(entity_id(9), 2, "a");
    assert_eq!(
        Log::new(EntityType::Task, [create, stray.clone()]),
        Err(Error::OtherEntity(stray.id()))
    );
}

#[test]
fn an_operation_of_another_type_than_the_log_is_rejected() {
    let create = create();
    let entity = entity_of(&create);
    let identity = trail_op::Record::parse(format!(
        r#"{{"entity":"{entity}","lamport":2,"op":"set_body","payload":{{"body":"a"}},"source":"merge","ts":0,"type":"identity","v":1}}"#
    ).as_bytes()).unwrap();
    assert_eq!(
        Log::new(EntityType::Task, [create, identity.clone()]),
        Err(Error::OtherType(identity.id()))
    );
}

#[test]
fn a_log_stored_under_another_type_than_its_operations_is_rejected() {
    let create = create();
    assert_eq!(
        Log::new(EntityType::Project, [create.clone()]),
        Err(Error::OtherType(create.id()))
    );
}

#[test]
fn a_duplicate_operation_is_rejected() {
    let create = create();
    let body = set_body(entity_of(&create), 2, "a");
    assert_eq!(
        Log::new(EntityType::Task, [create, body.clone(), body.clone()]),
        Err(Error::Duplicate(body.id()))
    );
}

#[test]
fn a_supported_operation_with_an_invalid_payload_is_rejected_with_its_cause() {
    let create = create();
    let broken = encode(&operation(
        OpKind::SetBody,
        Some(entity_of(&create)),
        2,
        r#"{"body":1}"#,
    ));
    let error = Log::new(EntityType::Task, [create, broken.clone()]).unwrap_err();
    let Error::InvalidPayload {
        operation,
        source: trail_payload::Error::Json(trail_jcs::Error::Decode(source)),
    } = error
    else {
        panic!("expected a payload error, got {error:?}");
    };
    assert_eq!(operation, broken.id());
    assert!(source.to_string().contains("expected a string"), "{source}");
}

#[test]
fn a_create_whose_payload_misses_what_its_type_needs_is_rejected() {
    let create = encode(&operation(OpKind::Create, None, 1, r#"{"fields":{}}"#));
    assert_eq!(
        Log::new(EntityType::Task, [create.clone()]),
        Err(Error::InvalidPayload {
            operation: create.id(),
            source: trail_payload::Error::MissingMember("placement")
        })
    );
}

#[test]
fn a_conflict_or_resolve_that_targets_another_entity_is_rejected() {
    let create = create();
    let entity = entity_of(&create);
    let target = |entity: u8| format!(r#"{{"entity":"{}","part":"body"}}"#, id(entity));
    let other_entity = || trail_payload::Error::WrongForm {
        member: "targets",
        expected: "parts of the item that the change belongs to",
    };
    let conflict = encode(&operation(
        OpKind::Conflict,
        Some(entity),
        2,
        &format!(
            r#"{{"kind":"concurrent","metadata":{{"base":"{}"}},"parents":["{}"],"targets":[{}]}}"#,
            create.id(),
            create.id(),
            target(9)
        ),
    ));
    assert_eq!(
        Log::new(EntityType::Task, [create.clone(), conflict.clone()]),
        Err(Error::InvalidPayload {
            operation: conflict.id(),
            source: other_entity()
        })
    );

    for value in [r#", "value":"x""#, ""] {
        let resolve = encode(&operation(
            OpKind::Resolve,
            Some(entity),
            2,
            &format!(r#"{{"parents":[],"targets":[{}]{value}}}"#, target(9)),
        ));
        assert_eq!(
            Log::new(EntityType::Task, [create.clone(), resolve.clone()]),
            Err(Error::InvalidPayload {
                operation: resolve.id(),
                source: other_entity()
            })
        );
    }
}
