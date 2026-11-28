use trail_op::{EntityType, OpKind};
use trail_payload::{Decoded, Error, Payload};

use crate::support::{decoded, payload};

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
    assert_eq!(
        decoded(EntityType::Task, OpKind::SetBody, "{}"),
        Err(Error::MissingMember("body"))
    );
}

#[test]
fn set_body_with_a_body_that_is_not_text_is_corrupt() {
    assert_eq!(
        decoded(EntityType::Task, OpKind::SetBody, r#"{"body":null}"#),
        Err(Error::WrongForm {
            member: "body",
            expected: "a string"
        })
    );
}

#[test]
fn set_body_with_an_unknown_member_is_not_understood_even_when_it_is_also_incomplete() {
    assert_eq!(
        decoded(
            EntityType::Task,
            OpKind::SetBody,
            r#"{"format":"markdown"}"#
        ),
        Ok(Decoded::NotUnderstood)
    );
}
