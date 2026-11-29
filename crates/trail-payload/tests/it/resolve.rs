use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_op::{EntityType, OpKind};
use trail_payload::{
    Assignment, Decoded, Error, Part, Payload, Placement, Relation, Resolution, Resolve, Target,
};

use crate::support::{decoded, id, payload};

fn target(part: &str) -> String {
    target_of(1, part)
}

fn target_of(entity: u8, part: &str) -> String {
    format!(r#"{{"entity":"{}","part":"{part}"}}"#, id(entity))
}

fn json(parents: &str, targets: &[String], value: Option<&str>) -> String {
    let value = value
        .map(|v| format!(r#","value":{v}"#))
        .unwrap_or_default();
    format!(
        r#"{{"parents":[{parents}],"targets":[{}]{value}}}"#,
        targets.join(",")
    )
}

fn resolve(entity_type: EntityType, json: &str) -> Resolve {
    match payload(entity_type, OpKind::Resolve, json) {
        Payload::Resolve(resolve) => resolve,
        other => panic!("not a resolve: {other:?}"),
    }
}

fn wrong(member: &'static str, expected: &'static str) -> Result<Decoded, Error> {
    Err(Error::WrongForm { member, expected })
}

fn status_target() -> Target {
    Target {
        entity: id(1).parse::<EntityId>().unwrap(),
        part: Part::Field("status".parse().unwrap()),
    }
}

#[test]
fn a_resolve_without_a_value_closes_conflicts_and_changes_no_part() {
    let json = json("", &[target("field:status")], None);
    assert_eq!(
        resolve(EntityType::Task, &json),
        Resolve {
            parents: vec![],
            resolution: Resolution::Closes(vec![status_target()])
        }
    );
}

#[test]
fn a_merge_made_resolve_names_the_heads_it_observed() {
    let mut parents = [id(3), id(4)];
    parents.sort();
    let text = format!(r#""{}","{}""#, parents[0], parents[1]);
    let resolved = resolve(EntityType::Task, &json(&text, &[target("body")], None));
    assert_eq!(
        resolved.parents,
        parents
            .iter()
            .map(|p| p.parse::<OpId>().unwrap())
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_resolve_with_a_value_sets_the_one_part_it_targets() {
    let peer = id(5);
    let placement = format!(r#"{{"kind":"TASK","parent":null,"project":"{}"}}"#, id(2));
    for (part, value, expected) in [
        (
            "field:status",
            r#""COMPLETE""#,
            Assignment::Field {
                field: "status".parse().unwrap(),
                value: Value::String("COMPLETE".to_owned()),
            },
        ),
        (
            "field:status",
            "null",
            Assignment::Field {
                field: "status".parse().unwrap(),
                value: Value::Null,
            },
        ),
        ("body", r#""text""#, Assignment::Body("text".to_owned())),
        (
            &format!("relation:related:{peer}"),
            "false",
            Assignment::Relation {
                relation: Relation {
                    relation: "related".parse().unwrap(),
                    peer: peer.parse().unwrap(),
                },
                held: false,
            },
        ),
        (
            "placement",
            &placement,
            Assignment::Placement(Placement {
                kind: "TASK".to_owned(),
                parent: None,
                project: id(2).parse().unwrap(),
            }),
        ),
    ] {
        let resolved = resolve(EntityType::Task, &json("", &[target(part)], Some(value)));
        assert_eq!(
            resolved.resolution,
            Resolution::Sets {
                entity: id(1).parse().unwrap(),
                assignment: expected
            },
            "{part}"
        );
    }
}

#[test]
fn an_absent_value_is_not_a_null_value() {
    let absent = resolve(EntityType::Task, &json("", &[target("field:status")], None));
    let null = resolve(
        EntityType::Task,
        &json("", &[target("field:status")], Some("null")),
    );
    assert_ne!(absent, null);
}

#[test]
fn a_value_that_does_not_suit_the_part_is_corrupt() {
    let peer = id(5);
    for (part, value, expected) in [
        ("body", "null", wrong("value", "a string")),
        (
            &format!("relation:related:{peer}") as &str,
            r#""true""#,
            wrong("value", "true or false"),
        ),
        ("placement", "1", wrong("value", "an object")),
        (
            "placement",
            r#"{"kind":"TASK"}"#,
            Err(Error::MissingMember("parent")),
        ),
    ] {
        assert_eq!(
            decoded(
                EntityType::Task,
                OpKind::Resolve,
                &json("", &[target(part)], Some(value))
            ),
            expected,
            "{part}"
        );
    }
}

#[test]
fn a_resolve_with_a_placement_value_on_an_entity_that_is_not_a_task_is_corrupt() {
    let placement = format!(r#"{{"kind":"TASK","parent":null,"project":"{}"}}"#, id(2));
    assert_eq!(
        decoded(
            EntityType::Project,
            OpKind::Resolve,
            &json("", &[target("placement")], Some(&placement))
        ),
        Err(Error::NoPlacement)
    );
}

#[test]
fn a_resolve_with_a_value_has_exactly_one_target() {
    let mut two = [target("body"), target("field:status")];
    two.sort();
    assert_eq!(
        decoded(
            EntityType::Task,
            OpKind::Resolve,
            &json("", &two, Some(r#""x""#))
        ),
        wrong("targets", "exactly one target when there is a value")
    );
}

#[test]
fn a_resolve_needs_parents_and_targets() {
    assert_eq!(
        decoded(
            EntityType::Task,
            OpKind::Resolve,
            &format!(r#"{{"targets":[{}]}}"#, target("body"))
        ),
        Err(Error::MissingMember("parents"))
    );
    assert_eq!(
        decoded(EntityType::Task, OpKind::Resolve, r#"{"parents":[]}"#),
        Err(Error::MissingMember("targets"))
    );
    assert_eq!(
        decoded(EntityType::Task, OpKind::Resolve, &json("", &[], None)),
        wrong("targets", "a non-empty set of targets")
    );
}

#[test]
fn resolve_parents_are_a_set_of_ids() {
    let text = format!(r#""{0}","{0}""#, id(3));
    assert_eq!(
        decoded(
            EntityType::Task,
            OpKind::Resolve,
            &json(&text, &[target("body")], None)
        ),
        wrong("parents", "a set of IDs")
    );
}

#[test]
fn a_resolve_with_an_unknown_member_is_not_understood() {
    let json = json("", &[target("body")], None).replacen('{', r#"{"why":"x","#, 1);
    assert_eq!(
        decoded(EntityType::Task, OpKind::Resolve, &json),
        Ok(Decoded::NotUnderstood)
    );
}

#[test]
fn a_resolve_with_a_value_sets_a_part_of_its_own_entity() {
    assert_eq!(
        decoded(
            EntityType::Task,
            OpKind::Resolve,
            &json("", &[target_of(2, "body")], Some(r#""x""#))
        ),
        wrong("targets", "parts of the item that the change belongs to")
    );
}

#[test]
fn a_resolve_without_a_value_may_name_another_entity() {
    let json = json("", &[target_of(2, "body")], None);
    assert!(matches!(
        decoded(EntityType::Task, OpKind::Resolve, &json),
        Ok(Decoded::Understood(_))
    ));
}
