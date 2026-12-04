use trail_op::{EntityType, OpKind};
use trail_payload::Payload;

use crate::support::{assert_wire_error, decoded, payload};

#[test]
fn set_body_holds_the_whole_new_text() {
    assert_eq!(
        payload(
            EntityType::Task,
            OpKind::SetBody,
            r#"{"body":"line one\nline two"}"#
        ),
        Payload::SetBody("line one\nline two".to_owned())
    );
}

#[test]
fn set_body_without_a_body_is_corrupt() {
    assert_wire_error(
        decoded(EntityType::Task, OpKind::SetBody, "{}"),
        "missing field `body`",
    );
}

#[test]
fn set_body_with_a_body_that_is_not_text_is_corrupt() {
    assert_wire_error(
        decoded(EntityType::Task, OpKind::SetBody, r#"{"body":null}"#),
        "expected a string",
    );
}

#[test]
fn typed_payload_errors_name_the_bad_members_position() {
    use std::error::Error as _;

    let error = decoded(
        EntityType::Task,
        OpKind::SetBody,
        r#"{"body":{"not":"a string"}}"#,
    )
    .unwrap_err();
    let cause = error.source().unwrap().to_string();
    assert!(cause.contains("expected a string"), "{cause}");
    assert!(cause.contains("line 1 column"), "{cause}");
}

#[test]
fn set_body_with_an_unknown_member_is_corrupt() {
    assert!(
        decoded(
            EntityType::Task,
            OpKind::SetBody,
            r#"{"body":"hello","format":"markdown"}"#
        )
        .is_err()
    );
}
