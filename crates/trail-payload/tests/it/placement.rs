use trail_id::EntityId;
use trail_op::{EntityType, OpKind};
use trail_payload::{Error, Payload, Placement};

use crate::support::{decoded, id, payload};

fn entity(n: u8) -> EntityId {
    id(n).parse().unwrap()
}

#[test]
fn a_placement_without_a_parent_has_a_null_parent() {
    let json = format!(
        r#"{{"fields":{{}},"placement":{{"kind":"A-KIND-NOT-IN-THE-VOCABULARY","parent":null,"project":"{}"}}}}"#,
        id(2)
    );
    let Payload::Create(create) = payload(EntityType::Task, OpKind::Create, &json) else {
        panic!("expected task create");
    };
    assert_eq!(
        create.placement,
        Some(Placement {
            kind: "A-KIND-NOT-IN-THE-VOCABULARY".to_owned(),
            parent: None,
            project: entity(2),
        })
    );
}

#[test]
fn a_task_create_needs_a_placement_that_is_an_object() {
    assert_eq!(
        decoded(EntityType::Task, OpKind::Create, r#"{"fields":{}}"#),
        Err(Error::MissingMember("placement"))
    );
    assert_eq!(
        decoded(
            EntityType::Task,
            OpKind::Create,
            r#"{"fields":{},"placement":"TASK"}"#
        ),
        Err(Error::WrongForm {
            member: "placement",
            expected: "an object"
        })
    );
}

#[test]
fn a_placement_needs_a_kind_a_parent_and_a_project() {
    let project = id(2);
    for (placement, expected) in [
        (
            format!(r#"{{"parent":null,"project":"{project}"}}"#),
            Error::MissingMember("kind"),
        ),
        (
            format!(r#"{{"kind":"TASK","project":"{project}"}}"#),
            Error::MissingMember("parent"),
        ),
        (
            r#"{"kind":"TASK","parent":null}"#.to_owned(),
            Error::MissingMember("project"),
        ),
    ] {
        assert_eq!(
            decoded(
                EntityType::Task,
                OpKind::Create,
                &format!(r#"{{"fields":{{}},"placement":{placement}}}"#)
            ),
            Err(expected)
        );
    }
}

#[test]
fn a_placement_with_members_of_the_wrong_form_is_corrupt() {
    let project = id(2);
    for (placement, expected) in [
        (
            format!(r#"{{"kind":1,"parent":null,"project":"{project}"}}"#),
            Error::WrongForm {
                member: "kind",
                expected: "a string",
            },
        ),
        (
            format!(r#"{{"kind":"TASK","parent":"k3x9","project":"{project}"}}"#),
            Error::WrongForm {
                member: "parent",
                expected: "an ID or null",
            },
        ),
        (
            r#"{"kind":"TASK","parent":null,"project":null}"#.to_owned(),
            Error::WrongForm {
                member: "project",
                expected: "an ID",
            },
        ),
    ] {
        assert_eq!(
            decoded(
                EntityType::Task,
                OpKind::Create,
                &format!(r#"{{"fields":{{}},"placement":{placement}}}"#)
            ),
            Err(expected)
        );
    }
}

#[test]
fn a_placement_with_an_unknown_member_is_corrupt() {
    let json = format!(
        r#"{{"fields":{{}},"placement":{{"kind":"TASK","parent":null,"project":"{}","rank":1}}}}"#,
        id(2)
    );
    assert_eq!(
        decoded(EntityType::Task, OpKind::Create, &json),
        Err(Error::UnknownMember("rank".to_owned()))
    );
}
