use trail_id::{EntityId, OpId};
use trail_op::{Error, Foreign, Form, Record};

use crate::support::{Members, id};

fn not_understood(members: Members) -> (Record, Foreign) {
    let bytes = members.bytes();
    let record = Record::parse(&bytes).unwrap();
    assert_eq!(record.as_bytes(), bytes, "the record keeps its bytes");
    assert_eq!(record.id(), OpId::of(&bytes));
    let Form::NotUnderstood(foreign) = record.form().clone() else {
        panic!("understood: {:?}", record.form());
    };
    (record, foreign)
}

#[test]
fn an_operation_with_an_unknown_v_is_kept_whatever_its_other_members_hold() {
    let (_, foreign) = not_understood(
        Members::task_create()
            .set("v", "2")
            .set("payload", "5")
            .set("ts", r#""later""#)
            .set("shape", r#"{"new":[1,2]}"#)
            .without("nonce")
            .without("author"),
    );

    assert_eq!(foreign.v, 2);
    assert_eq!(foreign.entity_type.as_str(), "task");
    assert_eq!(foreign.op, "create");
    assert_eq!(foreign.entity, None);
    assert_eq!(foreign.lamport, 1);
    assert_eq!(foreign.resolves, []);
}

#[test]
fn an_operation_with_an_unknown_type_is_kept() {
    let (_, foreign) = not_understood(Members::task_create().set("type", r#""sprint""#));
    assert_eq!(foreign.entity_type.as_str(), "sprint");

    let longest = format!("a{}", "b".repeat(31));
    let (_, foreign) =
        not_understood(Members::task_create().set("type", format!(r#""{longest}""#)));
    assert_eq!(foreign.entity_type.as_str(), longest);
}

#[test]
fn an_operation_with_an_unknown_op_is_kept_with_its_entity_and_resolves() {
    let resolved = id(7);
    let (record, foreign) = not_understood(
        Members::task_create()
            .set("op", r#""frobnicate""#)
            .set("entity", format!(r#""{}""#, id(3)))
            .set("lamport", "9")
            .set("resolves", format!(r#"["{resolved}"]"#)),
    );

    assert_eq!(foreign.op, "frobnicate");
    assert_eq!(foreign.entity, Some(id(3).parse::<EntityId>().unwrap()));
    assert_eq!(foreign.lamport, 9);
    assert_eq!(foreign.resolves, [resolved.parse::<OpId>().unwrap()]);
    assert_eq!(record.entity(), id(3).parse::<EntityId>().unwrap());
}

#[test]
fn an_operation_with_an_unknown_member_is_kept_byte_for_byte() {
    let (record, foreign) = not_understood(Members::task_create().set("color", r#""red""#));

    assert_eq!((foreign.v, foreign.op.as_str()), (1, "create"));
    assert!(String::from_utf8_lossy(record.as_bytes()).contains(r#""color":"red""#));
}

#[test]
fn the_members_that_every_revision_keeps_are_still_checked() {
    for (members, expected) in [
        (
            Members::task_create().set("v", "2").set("lamport", "0"),
            Error::WrongForm {
                member: "lamport",
                expected: "a whole number from 1 to 2^53 - 1",
            },
        ),
        (
            Members::task_create().set("v", "2").set("resolves", "[]"),
            Error::WrongForm {
                member: "resolves",
                expected: "an array of IDs",
            },
        ),
        (
            Members::task_create()
                .set("v", "2")
                .set("op", r#""frobnicate""#),
            Error::MissingMember("entity"),
        ),
        (
            Members::task_create()
                .set("v", "2")
                .set("entity", format!(r#""{}""#, id(3))),
            Error::ForbiddenMember("entity"),
        ),
        (
            Members::task_create().set("v", "2").without("lamport"),
            Error::MissingMember("lamport"),
        ),
        (
            Members::task_create().set("v", "2").without("type"),
            Error::MissingMember("type"),
        ),
    ] {
        assert_eq!(Record::parse(&members.bytes()).unwrap_err(), expected);
    }
}
