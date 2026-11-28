use trail_jcs::{Number, Value};
use trail_op::{EntityType, OpKind};
use trail_payload::{Decoded, Error, FieldName, Payload};

use crate::support::{decoded, payload};

fn name(text: &str) -> FieldName {
    text.parse().unwrap()
}

#[test]
fn set_field_holds_the_field_and_any_json_value() {
    for (json, value) in [
        (
            r#""NEEDS REVIEW""#,
            Value::String("NEEDS REVIEW".to_owned()),
        ),
        ("[1,{\"a\":null}]", {
            let object = trail_jcs::Object::new([("a".to_owned(), Value::Null)]).unwrap();
            Value::Array(vec![
                Value::Number(Number::from_safe_integer(1).unwrap()),
                Value::Object(object),
            ])
        }),
        ("false", Value::Bool(false)),
    ] {
        assert_eq!(
            payload(
                EntityType::Task,
                OpKind::SetField,
                &format!(r#"{{"field":"status","value":{json}}}"#)
            ),
            Payload::SetField {
                field: name("status"),
                value
            }
        );
    }
}

#[test]
fn set_field_null_is_a_value_that_removes_the_field() {
    assert_eq!(
        payload(
            EntityType::Task,
            OpKind::SetField,
            r#"{"field":"assignee","value":null}"#
        ),
        Payload::SetField {
            field: name("assignee"),
            value: Value::Null
        }
    );
}

#[test]
fn set_field_needs_a_field_and_a_value() {
    assert_eq!(
        decoded(EntityType::Task, OpKind::SetField, r#"{"value":1}"#),
        Err(Error::MissingMember("field"))
    );
    assert_eq!(
        decoded(EntityType::Task, OpKind::SetField, r#"{"field":"status"}"#),
        Err(Error::MissingMember("value"))
    );
}

#[test]
fn set_field_with_a_field_name_that_is_not_allowed_is_corrupt() {
    let too_long = format!("a{}", "b".repeat(64));
    for field in [
        "Status",
        "",
        "1st",
        "with space",
        too_long.as_str(),
        "body",
        "created_at",
        "kind",
        "parent",
        "project",
        "updated_at",
        "blocked_by",
        "depends_on",
        "related",
    ] {
        assert_eq!(
            decoded(
                EntityType::Task,
                OpKind::SetField,
                &format!(r#"{{"field":"{field}","value":1}}"#)
            ),
            Err(Error::WrongForm {
                member: "field",
                expected: "a field name"
            }),
            "{field}"
        );
    }
    assert_eq!(
        decoded(
            EntityType::Task,
            OpKind::SetField,
            r#"{"field":7,"value":1}"#
        ),
        Err(Error::WrongForm {
            member: "field",
            expected: "a field name"
        })
    );
}

#[test]
fn set_field_accepts_the_longest_field_name() {
    let longest = format!("a{}", "b".repeat(63));
    let json = format!(r#"{{"field":"{longest}","value":1}}"#);
    assert!(matches!(
        decoded(EntityType::Task, OpKind::SetField, &json),
        Ok(Decoded::Understood(_))
    ));
}

#[test]
fn set_field_with_an_unknown_member_is_not_understood() {
    assert_eq!(
        decoded(
            EntityType::Task,
            OpKind::SetField,
            r#"{"field":"status","value":1,"unit":"x"}"#
        ),
        Ok(Decoded::NotUnderstood)
    );
}
