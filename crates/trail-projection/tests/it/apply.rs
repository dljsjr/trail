use trail_jcs::Value;
use trail_op::OpKind;
use trail_payload::{Placement, Relation};

use crate::support::{Build, Op, create_op, entity_id, id, placement_json};

fn text(text: &str) -> Value {
    Value::String(text.to_owned())
}

fn field(projection: &trail_projection::Projection, name: &str) -> Option<Value> {
    projection.fields.get(&name.parse().unwrap()).cloned()
}

fn set_field(lamport: u64, name: &str, json: &str) -> Op {
    Op::new(
        OpKind::SetField,
        lamport,
        &format!(r#"{{"field":"{name}","value":{json}}}"#),
    )
}

fn relation(peer: u8) -> Relation {
    Relation {
        relation: "blocked_by".parse().unwrap(),
        peer: entity_id(peer),
    }
}

fn relation_json(peer: u8) -> String {
    format!(r#"{{"relation":"blocked_by","peer":"{}"}}"#, id(peer))
}

#[test]
fn a_create_sets_every_part_to_its_initial_value() {
    let projection = Build::new(create_op("First", Some("Body text"))).project();

    assert_eq!(field(&projection, "title"), Some(text("First")));
    assert_eq!(field(&projection, "status"), Some(text("NOT STARTED")));
    assert_eq!(projection.body, "Body text");
    assert_eq!(
        projection.placement,
        Some(Placement {
            kind: "TASK".to_owned(),
            parent: None,
            project: entity_id(2)
        })
    );
    assert!(projection.relations.is_empty());
    assert!(projection.open_conflicts.is_empty());
    assert_eq!(projection.entity_type.as_str(), "task");
}

#[test]
fn a_create_without_a_body_has_the_empty_body() {
    assert_eq!(Build::new(create_op("First", None)).project().body, "");
}

#[test]
fn the_projection_names_its_entity() {
    let build = Build::new(create_op("First", None));
    assert_eq!(build.project().entity, build.entity());
}

#[test]
fn set_field_sets_a_field_to_any_json_value() {
    let mut build = Build::new(create_op("First", None));
    build.add(set_field(2, "status", r#""IN PROGRESS""#));
    build.add(set_field(3, "estimate", r#"{"hours":[1,2]}"#));

    let projection = build.project();
    assert_eq!(field(&projection, "status"), Some(text("IN PROGRESS")));
    assert!(matches!(
        field(&projection, "estimate"),
        Some(Value::Object(_))
    ));
}

#[test]
fn set_field_null_removes_the_field() {
    let mut build = Build::new(create_op("First", None));
    build.add(set_field(2, "status", "null"));

    assert_eq!(field(&build.project(), "status"), None);
}

#[test]
fn a_field_has_the_value_of_the_last_operation_in_log_order() {
    let mut build = Build::new(create_op("First", None));
    let a = build.add(set_field(2, "status", r#""A""#));
    let b = build.add(set_field(2, "status", r#""B""#));
    let last = if a > b { "A" } else { "B" };
    build.add(set_field(3, "priority", r#""HIGH""#));

    assert_eq!(field(&build.project(), "status"), Some(text(last)));
}

#[test]
fn set_body_replaces_the_whole_body() {
    let mut build = Build::new(create_op("First", Some("old")));
    build.add(Op::new(OpKind::SetBody, 2, r#"{"body":"new\ntext"}"#));
    assert_eq!(build.project().body, "new\ntext");

    build.add(Op::new(OpKind::SetBody, 3, r#"{"body":""}"#));
    assert_eq!(build.project().body, "");
}

#[test]
fn a_relation_is_held_after_add_and_not_after_remove() {
    let mut build = Build::new(create_op("First", None));
    build.add(Op::new(OpKind::AddRelation, 2, &relation_json(4)));
    build.add(Op::new(OpKind::AddRelation, 3, &relation_json(5)));
    assert_eq!(build.project().relations.into_iter().collect::<Vec<_>>(), {
        let mut held = vec![relation(4), relation(5)];
        held.sort();
        held
    });

    build.add(Op::new(OpKind::RemoveRelation, 4, &relation_json(4)));
    assert_eq!(
        build.project().relations.into_iter().collect::<Vec<_>>(),
        [relation(5)]
    );
}

#[test]
fn adding_a_held_relation_or_removing_one_that_is_not_held_changes_nothing() {
    let mut build = Build::new(create_op("First", None));
    build.add(Op::new(OpKind::RemoveRelation, 2, &relation_json(4)));
    assert!(build.project().relations.is_empty());

    build.add(Op::new(OpKind::AddRelation, 3, &relation_json(4)));
    build.add(Op::new(OpKind::AddRelation, 4, &relation_json(4)));
    assert_eq!(build.project().relations.len(), 1);
}

#[test]
fn move_replaces_the_whole_placement() {
    let mut build = Build::new(create_op("First", None));
    build.add(Op::new(
        OpKind::Move,
        2,
        &format!(r#"{{"placement":{}}}"#, placement_json("SUBTASK", Some(3))),
    ));

    assert_eq!(
        build.project().placement,
        Some(Placement {
            kind: "SUBTASK".to_owned(),
            parent: Some(entity_id(3)),
            project: entity_id(2)
        })
    );
}

#[test]
fn projection_does_not_check_field_names_and_values_against_the_schema() {
    let mut build = Build::new(create_op("First", None));
    build.add(set_field(2, "status", r#""NOT A STATUS""#));
    build.add(set_field(3, "priority", "42"));

    let projection = build.project();
    assert_eq!(field(&projection, "status"), Some(text("NOT A STATUS")));
    assert!(matches!(
        field(&projection, "priority"),
        Some(Value::Number(_))
    ));
}
