use trail_log::{Error, Log};
use trail_op::{EntityType, OpKind};

use crate::support::{
    create, create_payload, encode, entity_id, entity_of, id, operation, set_body, type_name,
    with_v2,
};

#[test]
fn an_empty_log_is_rejected() {
    assert_eq!(Log::new(&type_name("task"), []), Err(Error::Empty));
}

#[test]
fn a_log_whose_first_operation_is_not_a_create_is_rejected() {
    let create = create();
    let first = set_body(entity_of(&create), 1, "a");
    let second = set_body(entity_of(&create), 2, "b");
    assert_eq!(
        Log::new(&type_name("task"), [first.clone(), second]),
        Err(Error::FirstNotCreate(first.id()))
    );
}

#[test]
fn a_create_after_the_first_operation_is_rejected() {
    let create = create();
    let other = encode(&operation(OpKind::Create, None, 2, &create_payload("U")));
    assert_eq!(
        Log::new(&type_name("task"), [create, other.clone()]),
        Err(Error::SecondCreate(other.id()))
    );
}

#[test]
fn an_operation_of_another_entity_is_rejected() {
    let create = create();
    let stray = set_body(entity_id(9), 2, "a");
    assert_eq!(
        Log::new(&type_name("task"), [create, stray.clone()]),
        Err(Error::OtherEntity(stray.id()))
    );
}

#[test]
fn an_operation_of_another_type_than_the_log_is_rejected() {
    let create = create();
    let mut identity = operation(
        OpKind::SetBody,
        Some(entity_of(&create)),
        2,
        r#"{"body":"a"}"#,
    );
    identity.entity_type = EntityType::Identity;
    let identity = encode(&identity);
    assert_eq!(
        Log::new(&type_name("task"), [create, identity.clone()]),
        Err(Error::OtherType(identity.id()))
    );
}

#[test]
fn a_log_stored_under_another_type_than_its_operations_is_rejected() {
    let create = create();
    assert_eq!(
        Log::new(&type_name("project"), [create.clone()]),
        Err(Error::OtherType(create.id()))
    );
}

#[test]
fn a_duplicate_operation_is_rejected() {
    let create = create();
    let body = set_body(entity_of(&create), 2, "a");
    assert_eq!(
        Log::new(&type_name("task"), [create, body.clone(), body.clone()]),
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
    let error = Log::new(&type_name("task"), [create, broken.clone()]).unwrap_err();
    assert_eq!(
        error,
        Error::InvalidPayload {
            operation: broken.id(),
            source: trail_payload::Error::WrongForm {
                member: "body",
                expected: "a string"
            }
        }
    );
    assert!(std::error::Error::source(&error).is_some());
}

#[test]
fn a_create_whose_payload_misses_what_its_type_needs_is_rejected() {
    let create = encode(&operation(OpKind::Create, None, 1, r#"{"fields":{}}"#));
    assert_eq!(
        Log::new(&type_name("task"), [create.clone()]),
        Err(Error::InvalidPayload {
            operation: create.id(),
            source: trail_payload::Error::MissingMember("placement")
        })
    );
}

#[test]
fn a_log_that_starts_with_a_create_the_reader_does_not_understand_is_valid() {
    let create = with_v2(&create());
    let log = Log::new(&type_name("task"), [create.clone()]).unwrap();
    assert_eq!(log.entity(), create.id().into());
}

#[test]
fn an_operation_that_sets_or_concurs_on_a_part_of_another_entity_is_rejected() {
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
        Log::new(&type_name("task"), [create.clone(), conflict.clone()]),
        Err(Error::InvalidPayload {
            operation: conflict.id(),
            source: other_entity()
        })
    );

    let resolve = encode(&operation(
        OpKind::Resolve,
        Some(entity),
        2,
        &format!(r#"{{"parents":[],"targets":[{}],"value":"x"}}"#, target(9)),
    ));
    assert_eq!(
        Log::new(&type_name("task"), [create, resolve.clone()]),
        Err(Error::InvalidPayload {
            operation: resolve.id(),
            source: other_entity()
        })
    );
}

#[test]
fn a_resolve_without_a_value_and_a_rule_conflict_may_name_other_entities() {
    let create = create();
    let entity = entity_of(&create);
    let target = format!(r#"{{"entity":"{}","part":"body"}}"#, id(9));
    let rule = encode(&operation(
        OpKind::Conflict,
        Some(entity),
        2,
        &format!(
            r#"{{"kind":"rule","metadata":{{"rule":"r"}},"parents":["{}"],"targets":[{target}]}}"#,
            id(8)
        ),
    ));
    let closes = encode(&operation(
        OpKind::Resolve,
        Some(entity),
        3,
        &format!(r#"{{"parents":[],"targets":[{target}]}}"#),
    ));
    assert!(Log::new(&type_name("task"), [create, rule, closes]).is_ok());
}
