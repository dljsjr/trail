use trail_log::{Error, Log};
use trail_op::OpKind;
use trail_payload::Payload;

use crate::support::{
    create, encode, entity_id, entity_of, operation, set_body, type_name, with_v2,
};

#[test]
fn a_log_of_understood_operations_does_not_hold_operations_it_does_not_understand() {
    let create = create();
    let log = Log::new(
        &type_name("task"),
        [set_body(entity_of(&create), 2, "a"), create],
    )
    .unwrap();

    assert!(!log.holds_operations_not_understood());
    assert!(
        log.entries()
            .iter()
            .all(|entry| entry.understood().is_some())
    );
}

#[test]
fn an_understood_entry_gives_its_operation_and_decoded_payload() {
    let create = create();
    let log = Log::new(
        &type_name("task"),
        [set_body(entity_of(&create), 2, "a"), create],
    )
    .unwrap();

    let (operation, payload) = log.entries()[1].understood().unwrap();
    assert_eq!(operation.kind, OpKind::SetBody);
    assert_eq!(*payload, Payload::SetBody("a".to_owned()));
}

#[test]
fn operations_of_a_later_revision_stay_in_the_log_in_order_unread() {
    let create = create();
    let entity = entity_of(&create);
    let newer = with_v2(&set_body(entity, 2, "a"));
    let last = set_body(entity, 3, "b");

    let log = Log::new(&type_name("task"), [last.clone(), newer.clone(), create]).unwrap();

    assert!(log.holds_operations_not_understood());
    assert_eq!(log.entries()[1].record().as_bytes(), newer.as_bytes());
    assert!(log.entries()[1].understood().is_none());
    assert!(log.entries()[2].understood().is_some());
    assert_eq!(log.next_lamport(), 4);
}

#[test]
fn an_operation_with_a_payload_member_this_reader_does_not_know_stays_in_the_log_unread() {
    let create = create();
    let entity = entity_of(&create);
    let newer = encode(&operation(
        OpKind::SetBody,
        Some(entity),
        2,
        r#"{"body":"a","format":"markdown"}"#,
    ));

    let log = Log::new(&type_name("task"), [create, newer.clone()]).unwrap();

    assert!(log.holds_operations_not_understood());
    assert_eq!(log.entries()[1].record().as_bytes(), newer.as_bytes());
    assert!(log.entries()[1].understood().is_none());
}

#[test]
fn an_operation_that_is_not_understood_is_still_checked_for_its_entity_and_type() {
    let create = create();
    let stray = with_v2(&set_body(entity_id(9), 2, "a"));
    assert_eq!(
        Log::new(&type_name("task"), [create, stray.clone()]),
        Err(Error::OtherEntity(stray.id()))
    );
}
