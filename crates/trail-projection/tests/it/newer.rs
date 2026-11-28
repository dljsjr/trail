use trail_jcs::Value;
use trail_op::{OpKind, Record};

use crate::support::{Build, Op, create_op};

fn with_v2(record: &Record) -> Record {
    let text = std::str::from_utf8(record.as_bytes()).unwrap();
    Record::parse(text.replacen(r#""v":1"#, r#""v":2"#, 1).as_bytes()).unwrap()
}

fn status(projection: &trail_projection::Projection) -> Option<Value> {
    projection.fields.get(&"status".parse().unwrap()).cloned()
}

fn set_status(lamport: u64, status: &str) -> Op {
    Op::new(
        OpKind::SetField,
        lamport,
        &format!(r#"{{"field":"status","value":"{status}"}}"#),
    )
}

#[test]
fn a_log_of_understood_operations_does_not_hold_newer_data() {
    let mut build = Build::new(create_op("First", None));
    build.add(set_status(2, "IN PROGRESS"));

    assert!(!build.project().holds_newer_data);
}

#[test]
fn an_operation_of_a_later_revision_is_not_applied_and_marks_the_entity() {
    let mut build = Build::new(create_op("First", None));
    let entity = build.entity();
    let newer = set_status(2, "NEWER").of(entity).record();
    build.add_record(with_v2(&newer));

    let projection = build.project();
    assert!(projection.holds_newer_data);
    assert_eq!(
        status(&projection),
        Some(Value::String("NOT STARTED".to_owned()))
    );
}

#[test]
fn an_operation_with_a_payload_member_this_reader_does_not_know_is_not_applied_and_marks_the_entity()
 {
    let mut build = Build::new(create_op("First", None));
    build.add(Op::new(
        OpKind::SetField,
        2,
        r#"{"field":"status","value":"NEWER","unit":"x"}"#,
    ));

    let projection = build.project();
    assert!(projection.holds_newer_data);
    assert_eq!(
        status(&projection),
        Some(Value::String("NOT STARTED".to_owned()))
    );
}

#[test]
fn understood_operations_after_one_that_is_not_understood_are_still_applied() {
    let mut build = Build::new(create_op("First", None));
    let entity = build.entity();
    build.add_record(with_v2(&set_status(2, "NEWER").of(entity).record()));
    build.add(set_status(3, "IN PROGRESS"));

    let projection = build.project();
    assert!(projection.holds_newer_data);
    assert_eq!(
        status(&projection),
        Some(Value::String("IN PROGRESS".to_owned()))
    );
}

#[test]
fn the_resolves_of_an_operation_that_is_not_understood_still_close_conflicts() {
    let mut build = Build::new(create_op("First", None));
    let entity = build.entity();
    let conflict = build.add(Op::new(
        OpKind::Conflict,
        2,
        &format!(
            r#"{{"kind":"concurrent","metadata":{{"base":"{create}"}},"parents":["{create}"],"targets":[{{"entity":"{entity}","part":"body"}}]}}"#,
            create = build.create_id()
        ),
    ));
    let newer = set_status(3, "NEWER")
        .of(entity)
        .resolving(&[conflict])
        .record();
    build.add_record(with_v2(&newer));

    let projection = build.project();
    assert!(projection.open_conflicts.is_empty());
    assert!(projection.holds_newer_data);
}

#[test]
fn a_conflict_that_is_not_understood_is_not_listed_as_open() {
    let mut build = Build::new(create_op("First", None));
    let entity = build.entity();
    let conflict = Op::new(
        OpKind::Conflict,
        2,
        &format!(
            r#"{{"kind":"concurrent","metadata":{{"base":"{create}"}},"parents":["{create}"],"targets":[{{"entity":"{entity}","part":"body"}}]}}"#,
            create = build.create_id()
        ),
    )
    .of(entity)
    .record();
    build.add_record(with_v2(&conflict));

    let projection = build.project();
    assert!(projection.open_conflicts.is_empty());
    assert!(projection.holds_newer_data);
}

#[test]
fn a_create_that_is_not_understood_leaves_an_empty_projection_that_holds_newer_data() {
    let create = with_v2(&create_op("First", Some("Body")).record());
    let log = trail_log::Log::new(&"task".parse().unwrap(), [create]).unwrap();

    let projection = trail_projection::project(&log);
    assert!(projection.holds_newer_data);
    assert!(projection.fields.is_empty());
    assert_eq!(projection.body, "");
    assert_eq!(projection.placement, None);
    assert_eq!(projection.created_at, None);
}
