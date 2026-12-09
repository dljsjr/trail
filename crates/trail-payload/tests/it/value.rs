use trail_jcs::Value;
use trail_op::{EntityType, OpKind};
use trail_payload::{Part, PartValue, Payload};

use crate::support::{id, payload};

fn part(text: &str) -> Part {
    text.parse().unwrap()
}

fn text(text: &str) -> Value {
    Value::String(text.to_owned())
}

fn placement_json() -> String {
    format!(r#"{{"kind":"TASK","project":"{}"}}"#, id(2))
}

#[test]
fn looking_up_the_body_borrows_its_text() {
    let payload = payload(
        EntityType::Task,
        OpKind::SetBody,
        r#"{"body":"the original text"}"#,
    );
    let Payload::SetBody(text) = &payload else {
        panic!("the fixture sets a body");
    };

    let body = payload.body_value().unwrap();

    assert_eq!(body.as_ptr(), text.as_ptr());
}

#[test]
fn looking_up_a_field_borrows_its_value() {
    let payload = payload(
        EntityType::Task,
        OpKind::SetField,
        r#"{"field":"title","value":"the original title"}"#,
    );
    let Payload::SetField { field, value } = &payload else {
        panic!("the fixture sets a field");
    };

    let read = payload.field_value(field).flatten().unwrap();

    assert_eq!(
        read.as_str().unwrap().as_ptr(),
        value.as_str().unwrap().as_ptr()
    );
}

#[test]
fn an_operation_that_sets_a_part_gives_it_a_value() {
    let relation = format!("relation:related:{}", id(4));
    let relation_json = format!(r#"{{"relation":"related","peer":"{}"}}"#, id(4));
    for (kind, json, set, value) in [
        (
            OpKind::SetField,
            r#"{"field":"status","value":"X"}"#,
            "field:status",
            PartValue::Field(Some(text("X"))),
        ),
        (
            OpKind::UnsetField,
            r#"{"field":"status"}"#,
            "field:status",
            PartValue::Field(None),
        ),
        (
            OpKind::SetBody,
            r#"{"body":"b"}"#,
            "body",
            PartValue::Body("b".to_owned()),
        ),
        (
            OpKind::AddRelation,
            &relation_json,
            &relation,
            PartValue::Relation(true),
        ),
        (
            OpKind::RemoveRelation,
            &relation_json,
            &relation,
            PartValue::Relation(false),
        ),
    ] {
        let payload = payload(EntityType::Task, kind, json);

        assert_eq!(
            payload.value_for(&part(set)).map(PartValue::from),
            Some(value),
            "{json}"
        );
        assert_eq!(payload.value_for(&part("field:other")), None, "{json}");
    }
}

#[test]
fn a_create_gives_every_part_its_initial_value() {
    let relation = format!("relation:related:{}", id(4));
    let task = payload(
        EntityType::Task,
        OpKind::Create,
        &format!(
            r#"{{"fields":{{"title":"T"}},"placement":{}}}"#,
            placement_json()
        ),
    );
    for (of, value) in [
        ("field:title", PartValue::Field(Some(text("T")))),
        ("field:status", PartValue::Field(None)),
        ("body", PartValue::Body(String::new())),
        (&relation, PartValue::Relation(false)),
    ] {
        assert_eq!(
            task.value_for(&part(of)).map(PartValue::from),
            Some(value),
            "{of}"
        );
    }
    let project = payload(
        EntityType::Project,
        OpKind::Create,
        r#"{"fields":{},"body":"About"}"#,
    );
    assert_eq!(
        project.value_for(&part("body")).map(PartValue::from),
        Some(PartValue::Body("About".to_owned()))
    );
}

#[test]
fn an_operation_that_changes_nothing_gives_no_value() {
    let conflict = format!(
        r#"{{"kind":"concurrent","parents":["{}"],"targets":[{{"entity":"{}","part":"body"}}],"metadata":{{"base":"{}"}}}}"#,
        id(3),
        id(1),
        id(2)
    );
    let closes = format!(
        r#"{{"parents":[],"targets":[{{"entity":"{}","part":"body"}}]}}"#,
        id(1)
    );
    for (kind, json) in [(OpKind::Conflict, conflict), (OpKind::Resolve, closes)] {
        let payload = payload(EntityType::Task, kind, &json);

        assert_eq!(payload.value_for(&part("body")), None, "{json}");
    }
}
