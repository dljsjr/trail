use trail_op::{EntityType, OpKind};
use trail_payload::Error;

use crate::support::{decoded, id};

#[test]
fn a_placement_with_a_null_parent_is_corrupt() {
    let json = format!(
        r#"{{"fields":{{}},"placement":{{"kind":"TASK","parent":null,"project":"{}"}}}}"#,
        id(2)
    );
    crate::support::assert_wire_error(
        decoded(EntityType::Task, OpKind::Create, &json),
        "expected a string",
    );
}

#[test]
fn a_task_create_needs_a_placement_that_is_an_object() {
    assert_eq!(
        decoded(EntityType::Task, OpKind::Create, r#"{"fields":{}}"#),
        Err(Error::MissingMember("placement"))
    );
    crate::support::assert_wire_error(
        decoded(
            EntityType::Task,
            OpKind::Create,
            r#"{"fields":{},"placement":"TASK"}"#,
        ),
        "expected a JSON object",
    );
}

#[test]
fn placement_is_not_an_array_of_members() {
    let json = format!(r#"{{"fields":{{}},"placement":["TASK",null,"{}"]}}"#, id(2));
    assert!(decoded(EntityType::Task, OpKind::Create, &json).is_err());
}

#[test]
fn a_placement_needs_a_kind_and_a_project() {
    let project = id(2);
    for (placement, member) in [
        (format!(r#"{{"project":"{project}"}}"#), "kind"),
        (r#"{"kind":"TASK"}"#.to_owned(), "project"),
    ] {
        let json = format!(r#"{{"fields":{{}},"placement":{placement}}}"#);
        crate::support::assert_wire_error(
            decoded(EntityType::Task, OpKind::Create, &json),
            &format!("missing field `{member}`"),
        );
    }
}

#[test]
fn a_placement_with_members_of_the_wrong_form_is_corrupt() {
    let project = id(2);
    for placement in [
        format!(r#"{{"kind":1,"project":"{project}"}}"#),
        r#"{"kind":"TASK","project":null}"#.to_owned(),
    ] {
        let json = format!(r#"{{"fields":{{}},"placement":{placement}}}"#);
        crate::support::assert_wire_error(
            decoded(EntityType::Task, OpKind::Create, &json),
            "expected a string",
        );
    }
    let json = format!(
        r#"{{"fields":{{}},"placement":{{"kind":"TASK","parent":"k3x9","project":"{project}"}}}}"#
    );
    assert_eq!(
        decoded(EntityType::Task, OpKind::Create, &json),
        Err(Error::WrongForm {
            member: "parent",
            expected: "an ID",
        })
    );
}

#[test]
fn a_placement_with_an_unknown_member_is_corrupt() {
    let json = format!(
        r#"{{"fields":{{}},"placement":{{"kind":"TASK","project":"{}","rank":1}}}}"#,
        id(2)
    );
    crate::support::assert_wire_error(
        decoded(EntityType::Task, OpKind::Create, &json),
        "unknown field `rank`",
    );
}
