use trail_id::{EntityId, OpId};
use trail_op::{EntityType, Form, OpKind, Record, Source};

use crate::support::{Members, id};

#[test]
fn parses_a_create_into_a_typed_operation_that_keeps_its_bytes() {
    let bytes = Members::task_create().bytes();

    let record = Record::parse(&bytes).unwrap();

    let Form::Understood(operation) = record.form() else {
        panic!("not understood: {:?}", record.form());
    };
    assert_eq!(record.as_bytes(), bytes);
    assert_eq!(record.id(), OpId::of(&bytes));
    assert_eq!(operation.entity_type, EntityType::Task);
    assert_eq!(operation.kind, OpKind::Create);
    assert_eq!(operation.entity, None);
    assert_eq!(operation.lamport, 1);
    assert_eq!(operation.ts, 1795824000000);
    assert_eq!(operation.author, Some(id(1).parse::<EntityId>().unwrap()));
    assert_eq!(operation.source, Source::Command);
    assert_eq!(operation.resolves, []);
    assert_eq!(operation.meta, None);
    assert!(operation.nonce.is_some());
    assert!(operation.payload.as_bytes().starts_with(br#"{"fields":{"#));
}

#[test]
fn accepts_any_other_source_string() {
    let bytes = Members::task_create()
        .set("source", r#""importer-x""#)
        .bytes();

    let record = Record::parse(&bytes).unwrap();

    let Form::Understood(operation) = record.form() else {
        panic!("not understood");
    };
    assert_eq!(operation.source, Source::Other("importer-x".to_owned()));
}

#[test]
fn parses_resolves_and_meta() {
    let (low, high) = (id(10).min(id(11)), id(10).max(id(11)));
    let bytes = Members::task_create()
        .set("resolves", format!(r#"["{low}","{high}"]"#))
        .set("meta", r#"{"legacy":{"commit":"abc"}}"#)
        .bytes();

    let record = Record::parse(&bytes).unwrap();

    let Form::Understood(operation) = record.form() else {
        panic!("not understood");
    };
    assert_eq!(
        operation.resolves,
        [low.parse::<OpId>().unwrap(), high.parse().unwrap()]
    );
    assert_eq!(
        operation.meta.as_ref().unwrap().as_bytes(),
        br#"{"legacy":{"commit":"abc"}}"#
    );
}

#[test]
fn an_identity_create_may_have_no_author() {
    let bytes = Members::task_create()
        .set("type", r#""identity""#)
        .without("author")
        .bytes();

    let record = Record::parse(&bytes).unwrap();

    let Form::Understood(operation) = record.form() else {
        panic!("not understood");
    };
    assert_eq!(operation.author, None);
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

    let Form::Understood(operation) = record.form() else {
        panic!("not understood");
    };
    assert_eq!((&operation.nonce, &operation.author), (&None, &None));
    assert_eq!(operation.source, Source::Merge);
    assert_eq!(operation.kind, OpKind::Conflict);
}
