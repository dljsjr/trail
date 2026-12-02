use trail_jcs::{Value, canonicalize};
use trail_op::{EntityType, OpKind};
use trail_payload::{Part, PartValue, Placement};

use crate::support::{id, payload};

fn part(text: &str) -> Part {
    text.parse().unwrap()
}

fn text(text: &str) -> Value {
    Value::String(text.to_owned())
}

fn placement() -> Placement {
    Placement {
        kind: "TASK".to_owned(),
        parent: None,
        project: id(2).parse().unwrap(),
    }
}

fn placement_json() -> String {
    format!(r#"{{"kind":"TASK","parent":null,"project":"{}"}}"#, id(2))
}

#[test]
fn an_operation_that_sets_a_part_gives_it_a_value() {
    let relation = format!("relation:related:{}", id(4));
    let relation_json = format!(r#"{{"relation":"related","peer":"{}"}}"#, id(4));
    let move_json = format!(r#"{{"placement":{}}}"#, placement_json());
    let resolve_json = format!(
        r#"{{"parents":[],"targets":[{{"entity":"{}","part":"body"}}],"value":"merged"}}"#,
        id(1)
    );
    for (kind, json, set, value) in [
        (
            OpKind::SetField,
            r#"{"field":"status","value":"X"}"#,
            "field:status",
            PartValue::Field(text("X")),
        ),
        (
            OpKind::SetField,
            r#"{"field":"status","value":null}"#,
            "field:status",
            PartValue::Field(Value::Null),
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
        (
            OpKind::Move,
            &move_json,
            "placement",
            PartValue::Placement(placement()),
        ),
        (
            OpKind::Resolve,
            &resolve_json,
            "body",
            PartValue::Body("merged".to_owned()),
        ),
    ] {
        let payload = payload(EntityType::Task, kind, json);

        assert_eq!(payload.value_for(&part(set)), Some(value), "{json}");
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
        ("field:title", PartValue::Field(text("T"))),
        ("field:status", PartValue::Field(Value::Null)),
        ("body", PartValue::Body(String::new())),
        (&relation, PartValue::Relation(false)),
        ("placement", PartValue::Placement(placement())),
    ] {
        assert_eq!(task.value_for(&part(of)), Some(value), "{of}");
    }
    let project = payload(
        EntityType::Project,
        OpKind::Create,
        r#"{"fields":{},"body":"About"}"#,
    );
    assert_eq!(
        project.value_for(&part("body")),
        Some(PartValue::Body("About".to_owned()))
    );
    assert_eq!(project.value_for(&part("placement")), None);
}

#[test]
fn an_operation_that_changes_nothing_gives_no_value() {
    let conflict = format!(
        r#"{{"kind":"rule","parents":["{}"],"targets":[{{"entity":"{}","part":"body"}}],"metadata":{{"rule":"r"}}}}"#,
        id(3),
        id(1)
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

#[test]
fn a_value_is_the_json_that_an_operation_would_hold() {
    let canonical =
        |value: PartValue| String::from_utf8(canonicalize(&value.into()).unwrap()).unwrap();

    assert_eq!(canonical(PartValue::Field(Value::Null)), "null");
    assert_eq!(canonical(PartValue::Body("b".to_owned())), r#""b""#);
    assert_eq!(canonical(PartValue::Relation(true)), "true");
    assert_eq!(
        canonical(PartValue::Placement(placement())),
        placement_json()
    );
}
