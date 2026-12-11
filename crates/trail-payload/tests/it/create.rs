use std::collections::BTreeMap;

use trail_id::EntityId;
use trail_jcs::Value;
use trail_op::{EntityType, OpKind};
use trail_payload::{Create, Error, FieldName, Payload, Placement, TaskLocation};

use crate::support::{decoded, id, payload};

fn entity(n: u8) -> EntityId {
    id(n).parse().unwrap()
}

fn text(text: &str) -> Value {
    Value::String(text.to_owned())
}

fn fields<const N: usize>(fields: [(&str, Value); N]) -> BTreeMap<FieldName, Value> {
    fields
        .into_iter()
        .map(|(name, value)| (name.parse().unwrap(), value))
        .collect()
}

fn task_placement() -> String {
    format!(r#"{{"kind":"TASK","project":"{}"}}"#, id(2))
}

#[test]
fn a_wrong_placement_kind_keeps_its_byte_position_in_the_payload() {
    let json = format!(
        r#"{{"fields":{{}},"placement":{{"kind":12,"project":"{}"}}}}"#,
        id(2)
    );

    let Err(Error::Json(trail_jcs::Error::Decode(source))) =
        decoded(EntityType::Task, OpKind::Create, &json)
    else {
        panic!("the kind has the wrong JSON type");
    };
    assert_eq!(
        source.to_string(),
        "invalid type: integer `12`, expected a string at line 1 column 35"
    );
}

#[test]
fn a_task_create_holds_fields_body_and_placement() {
    let json = format!(
        r#"{{"fields":{{"priority":"MEDIUM","title":"Import progress indicator","extra":[1]}},"body":"Show a bar.","placement":{}}}"#,
        task_placement()
    );
    let Payload::Create(create) = payload(EntityType::Task, OpKind::Create, &json) else {
        panic!("not a create");
    };

    assert_eq!(
        create.fields,
        fields([
            ("priority", text("MEDIUM")),
            ("title", text("Import progress indicator")),
            (
                "extra",
                Value::Array(vec![Value::Number(
                    trail_jcs::Number::from_safe_integer(1).unwrap()
                )])
            ),
        ])
    );
    assert_eq!(create.body, "Show a bar.");
    assert_eq!(
        create.location,
        Some(TaskLocation::Legacy(Placement {
            kind: "TASK".to_owned(),
            parent: None,
            project: entity(2)
        }))
    );
}

#[test]
fn writer_omits_an_empty_body_from_create() {
    let create = Create {
        fields: fields([("name", text("Trail"))]),
        body: String::new(),
        location: None,
    };
    let encoded = trail_payload::encode_create(create).unwrap();
    assert_eq!(
        encoded.to_bytes().unwrap(),
        br#"{"fields":{"name":"Trail"}}"#
    );
}

#[test]
fn a_create_without_a_body_has_the_empty_body() {
    let json = format!(r#"{{"fields":{{}},"placement":{}}}"#, task_placement());
    assert_eq!(
        payload(EntityType::Task, OpKind::Create, &json),
        Payload::Create(Create {
            fields: BTreeMap::new(),
            body: String::new(),
            location: Some(TaskLocation::Legacy(Placement {
                kind: "TASK".to_owned(),
                parent: None,
                project: entity(2)
            }))
        })
    );
}

#[test]
fn a_project_or_identity_create_has_no_placement() {
    for entity_type in [EntityType::Project, EntityType::Identity] {
        assert_eq!(
            payload(
                entity_type,
                OpKind::Create,
                r#"{"fields":{"name":"Trail"}}"#
            ),
            Payload::Create(Create {
                fields: fields([("name", text("Trail"))]),
                body: String::new(),
                location: None
            })
        );
    }
}

#[test]
fn a_create_needs_fields_that_are_an_object() {
    crate::support::assert_wire_error(
        decoded(EntityType::Identity, OpKind::Create, "{}"),
        "missing field `fields`",
    );
    crate::support::assert_wire_error(
        decoded(EntityType::Identity, OpKind::Create, r#"{"fields":[]}"#),
        "Expected a JSON object",
    );
}

#[test]
fn a_create_with_a_field_name_that_is_not_allowed_or_a_null_value_is_corrupt() {
    assert_eq!(
        decoded(
            EntityType::Identity,
            OpKind::Create,
            r#"{"fields":{"Name":"x"}}"#
        ),
        Err(Error::WrongForm {
            member: "fields",
            expected: "an object of field names and values that are not null"
        })
    );
    assert_eq!(
        decoded(
            EntityType::Identity,
            OpKind::Create,
            r#"{"fields":{"email":null}}"#
        ),
        Err(Error::WrongForm {
            member: "fields",
            expected: "an object of field names and values that are not null"
        })
    );
}

#[test]
fn a_create_with_a_body_that_is_not_text_is_corrupt() {
    for json in [r#"{"fields":{},"body":1}"#, r#"{"fields":{},"body":null}"#] {
        crate::support::assert_wire_error(
            decoded(EntityType::Identity, OpKind::Create, json),
            "expected a string",
        );
    }
}

#[test]
fn a_task_create_needs_a_placement_and_other_types_must_not_have_one() {
    assert_eq!(
        decoded(EntityType::Task, OpKind::Create, r#"{"fields":{}}"#),
        Err(Error::MissingMember("placement"))
    );
    let json = format!(r#"{{"fields":{{}},"placement":{}}}"#, task_placement());
    for entity_type in [EntityType::Project, EntityType::Identity] {
        assert_eq!(
            decoded(entity_type, OpKind::Create, &json),
            Err(Error::ForbiddenMember("placement"))
        );
    }
}

#[test]
fn a_create_with_an_unknown_member_is_corrupt() {
    crate::support::assert_wire_error(
        decoded(
            EntityType::Identity,
            OpKind::Create,
            r#"{"fields":{},"labels":[]}"#,
        ),
        "unknown field `labels`",
    );
}
