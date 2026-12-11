use trail_op::{EntityType, OpKind, Record};
use trail_payload::{Error, Payload, decode, encode_unset_field};

use crate::support::{assert_wire_error, decoded, operation_with_payload};

#[test]
fn unset_field_round_trips_as_a_payload_with_only_a_field_name() {
    let field = "resolution".parse().unwrap();
    let operation = operation_with_payload(
        EntityType::Task,
        OpKind::UnsetField,
        encode_unset_field(&field).unwrap(),
    );
    assert_eq!(
        operation.payload().to_bytes().unwrap(),
        br#"{"field":"resolution"}"#
    );

    let written = operation.encode().unwrap();
    let read = Record::parse(written.as_bytes()).unwrap();
    assert_eq!(
        decode(read.operation()).unwrap(),
        Payload::UnsetField { field }
    );
}

#[test]
fn unset_field_does_not_accept_a_value_member() {
    assert_wire_error(
        decoded(
            EntityType::Task,
            OpKind::UnsetField,
            r#"{"field":"resolution","value":null}"#,
        ),
        "unknown field `value`",
    );
}

#[test]
fn unset_field_requires_a_field_name() {
    assert_wire_error(
        decoded(EntityType::Task, OpKind::UnsetField, "{}"),
        "missing field `field`",
    );
    assert_eq!(
        decoded(
            EntityType::Task,
            OpKind::UnsetField,
            r#"{"field":"Resolution"}"#
        ),
        Err(Error::WrongForm {
            member: "field",
            expected: "a field name"
        })
    );
}
