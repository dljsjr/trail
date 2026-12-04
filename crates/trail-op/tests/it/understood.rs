use trail_id::{EntityId, OpId};
use trail_op::{EntityType, OpKind, Record, Source};

use crate::support::{Members, id};

#[test]
fn parses_a_create_into_a_typed_operation_that_keeps_its_bytes() {
    let bytes = Members::task_create().bytes();

    let record = Record::parse(&bytes).unwrap();

    let operation = record.operation();
    assert_eq!(record.as_bytes(), bytes);
    assert_eq!(record.id(), OpId::of(&bytes));
    assert_eq!(operation.entity_type(), EntityType::Task);
    assert_eq!(*operation.kind(), OpKind::Create);
    assert_eq!(operation.subject().entity(), None);
    assert_eq!(operation.lamport().get(), 1);
    assert_eq!(operation.ts.millis(), 1795824000000);
    assert_eq!(
        operation.origin().author(),
        Some(id(1).parse::<EntityId>().unwrap())
    );
    assert_eq!(operation.origin().source(), Source::Command);
    assert_eq!(operation.resolves(), []);
    assert!(operation.origin().nonce().is_some());
    assert!(operation.payload.as_bytes().starts_with(br#"{"fields":{"#));
}

#[test]
fn parses_resolves() {
    let (low, high) = (id(10).min(id(11)), id(10).max(id(11)));
    let bytes = Members::task_create()
        .set("resolves", format!(r#"["{low}","{high}"]"#))
        .bytes();

    let record = Record::parse(&bytes).unwrap();

    let operation = record.operation();
    assert_eq!(
        operation.resolves(),
        [low.parse::<OpId>().unwrap(), high.parse().unwrap()]
    );
}

#[test]
fn an_identity_create_may_have_no_author() {
    let bytes = Members::task_create()
        .set("type", r#""identity""#)
        .without("author")
        .bytes();

    let record = Record::parse(&bytes).unwrap();

    let operation = record.operation();
    assert_eq!(operation.origin().author(), None);
}

#[test]
fn a_merge_made_operation_has_neither_nonce_nor_author() {
    let bytes = Members::task_create()
        .without("author")
        .without("nonce")
        .set("source", r#""merge""#)
        .set("op", r#""conflict""#)
        .set("entity", format!(r#""{}""#, id(3)))
        .bytes();

    let record = Record::parse(&bytes).unwrap();

    let operation = record.operation();
    assert_eq!(
        (&operation.origin().nonce(), &operation.origin().author()),
        (&None, &None)
    );
    assert_eq!(operation.origin().source(), Source::Merge);
    assert_eq!(*operation.kind(), OpKind::Conflict);
}

#[test]
fn a_record_takes_its_place_in_a_log_by_lamport_time_and_then_by_id() {
    let at = |lamport: u64| {
        let members = Members::task_create().set("lamport", lamport.to_string());
        Record::parse(&members.bytes()).unwrap()
    };
    let (early, late) = (at(1), at(2));

    assert_eq!(early.log_order(), (1, early.id()));
    assert!(early.log_order() < late.log_order());
}
