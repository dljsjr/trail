use std::collections::BTreeMap;

use trail_id::EntityId;
use trail_jcs::Value;
use trail_op::{EntityType, OpKind};
use trail_payload::{Create, Error, FieldName, Payload, Placement};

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
    format!(r#"{{"kind":"TASK","parent":null,"project":"{}"}}"#, id(2))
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
        create.placement,
        Some(Placement {
            kind: "TASK".to_owned(),
            parent: None,
            project: entity(2)
        })
    );
}

#[test]
fn writer_omits_an_empty_body_from_create() {
    let create = Create {
        fields: fields([("name", text("Trail"))]),
        body: String::new(),
        placement: None,
    };
    let encoded = trail_payload::encode_create(create).unwrap();
    assert_eq!(encoded.as_bytes(), br#"{"fields":{"name":"Trail"}}"#);
}

#[test]
fn a_create_without_a_body_has_the_empty_body() {
    let json = format!(r#"{{"fields":{{}},"placement":{}}}"#, task_placement());
    assert_eq!(
        payload(EntityType::Task, OpKind::Create, &json),
        Payload::Create(Create {
            fields: BTreeMap::new(),
            body: String::new(),
            placement: Some(Placement {
                kind: "TASK".to_owned(),
                parent: None,
                project: entity(2)
            })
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
                placement: None
            })
        );
    }
}

#[test]
fn a_create_needs_fields_that_are_an_object() {
    assert_eq!(
        decoded(EntityType::Identity, OpKind::Create, "{}"),
        Err(Error::MissingMember("fields"))
    );
    assert_eq!(
        decoded(EntityType::Identity, OpKind::Create, r#"{"fields":[]}"#),
        Err(Error::WrongForm {
            member: "fields",
            expected: "an object"
        })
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
    assert_eq!(
        decoded(
            EntityType::Identity,
            OpKind::Create,
            r#"{"fields":{},"body":1}"#
        ),
        Err(Error::WrongForm {
            member: "body",
            expected: "a string"
        })
    );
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
    assert_eq!(
        decoded(
            EntityType::Identity,
            OpKind::Create,
            r#"{"fields":{},"labels":[]}"#
        ),
        Err(Error::UnknownMember("labels".to_owned()))
    );
}
