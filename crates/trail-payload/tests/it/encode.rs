use trail_jcs::{Value, parse};
use trail_op::{CanonicalObject, EntityType, OpKind};
use trail_payload::{
    Create, Decoded, Payload, Placement, decode, encode_create, encode_set_body, encode_set_field,
};

use crate::support::{id, operation};

fn round_trip(kind: OpKind, bytes: CanonicalObject) -> Decoded {
    let mut operation = operation(EntityType::Task, kind, "{}");
    operation.payload = bytes;
    decode(&operation).unwrap()
}

#[test]
fn create_preserves_placement_with_or_without_a_parent() {
    for parent in [None, Some(id(1).parse().unwrap())] {
        let create = Create {
            fields: [("title".parse().unwrap(), Value::String("Task".into()))].into(),
            body: "line 1\nline 2".into(),
            placement: Some(Placement {
                kind: if parent.is_some() { "SUBTASK" } else { "TASK" }.into(),
                parent,
                project: id(2).parse().unwrap(),
            }),
        };

        let encoded = encode_create(create.clone()).unwrap();
        assert_eq!(
            round_trip(OpKind::Create, encoded),
            Decoded::Understood(Payload::Create(create))
        );
    }
}

#[test]
fn set_field_preserves_a_nested_value_or_null() {
    for value in [parse(br#"{"nested":["name",true]}"#).unwrap(), Value::Null] {
        let field: trail_payload::FieldName = "field".parse().unwrap();
        let encoded = encode_set_field(field.clone(), value.clone()).unwrap();
        assert_eq!(
            round_trip(OpKind::SetField, encoded),
            Decoded::Understood(Payload::SetField { field, value })
        );
    }
}

#[test]
fn set_body_preserves_an_empty_or_multiline_body() {
    for body in ["", "a\nβ\n"] {
        let encoded = encode_set_body(body.into()).unwrap();
        assert_eq!(
            round_trip(OpKind::SetBody, encoded),
            Decoded::Understood(Payload::SetBody(body.into()))
        );
    }
}
