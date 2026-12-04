use trail_id::EntityId;
use trail_op::{EntityType, OpKind};
use trail_payload::{Error, Payload, Relation};

use crate::support::{decoded, id, payload};

fn relation(text: &str, peer: u8) -> Relation {
    Relation {
        relation: text.parse().unwrap(),
        peer: id(peer).parse::<EntityId>().unwrap(),
    }
}

fn json(text: &str, peer: u8) -> String {
    format!(r#"{{"relation":"{text}","peer":"{}"}}"#, id(peer))
}

#[test]
fn add_relation_and_remove_relation_hold_a_type_and_a_peer() {
    assert_eq!(
        payload(
            EntityType::Task,
            OpKind::AddRelation,
            &json("blocked_by", 4)
        ),
        Payload::AddRelation(relation("blocked_by", 4))
    );
    assert_eq!(
        payload(
            EntityType::Task,
            OpKind::RemoveRelation,
            &json("blocked_by", 4)
        ),
        Payload::RemoveRelation(relation("blocked_by", 4))
    );
}

#[test]
fn a_relation_type_that_format_1_does_not_define_is_accepted() {
    assert_eq!(
        payload(
            EntityType::Task,
            OpKind::AddRelation,
            &json("duplicates", 4)
        ),
        Payload::AddRelation(relation("duplicates", 4))
    );
}

#[test]
fn a_relation_needs_a_type_and_a_peer() {
    for kind in [OpKind::AddRelation, OpKind::RemoveRelation] {
        crate::support::assert_wire_error(
            decoded(
                EntityType::Task,
                kind.clone(),
                &format!(r#"{{"peer":"{}"}}"#, id(4)),
            ),
            "missing field `relation`",
        );
        crate::support::assert_wire_error(
            decoded(EntityType::Task, kind, r#"{"relation":"related"}"#),
            "missing field `peer`",
        );
    }
}

#[test]
fn a_relation_with_a_type_that_is_not_a_name_or_a_peer_that_is_not_an_id_is_corrupt() {
    assert_eq!(
        decoded(EntityType::Task, OpKind::AddRelation, &json("Blocked", 4)),
        Err(Error::WrongForm {
            member: "relation",
            expected: "a relation type"
        })
    );
    assert_eq!(
        decoded(
            EntityType::Task,
            OpKind::RemoveRelation,
            r#"{"relation":"related","peer":"k3x9"}"#
        ),
        Err(Error::WrongForm {
            member: "peer",
            expected: "an ID"
        })
    );
}

#[test]
fn a_relation_with_an_unknown_member_is_corrupt() {
    let with_weight = format!(r#"{{"relation":"related","peer":"{}","weight":2}}"#, id(4));
    crate::support::assert_wire_error(
        decoded(EntityType::Task, OpKind::AddRelation, &with_weight),
        "unknown field `weight`",
    );
}
