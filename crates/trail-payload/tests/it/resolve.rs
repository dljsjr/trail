use trail_id::{EntityId, OpId};
use trail_op::{EntityType, OpKind};
use trail_payload::{Error, Part, Payload, Resolve, Target};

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

fn wrong(member: &'static str, expected: &'static str) -> Result<Payload, Error> {
    Err(Error::WrongForm { member, expected })
}

fn status_target() -> Target {
    Target {
        entity: id(1).parse::<EntityId>().unwrap(),
        part: Part::Field("status".parse().unwrap()),
    }
}

#[test]
fn a_resolve_names_the_targets_of_the_conflicts_it_closes() {
    let json = json("", &[target("field:status")], None);
    assert_eq!(
        resolve(EntityType::Task, &json),
        Resolve {
            parents: vec![],
            targets: vec![status_target()]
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
fn a_resolve_with_a_value_member_is_corrupt() {
    for value in ["null", r#""DONE""#] {
        let json = json("", &[target("field:resolution")], Some(value));
        crate::support::assert_wire_error(
            decoded(EntityType::Task, OpKind::Resolve, &json),
            "unknown field `value`",
        );
    }
}

#[test]
fn a_resolve_needs_parents_and_targets() {
    crate::support::assert_wire_error(
        decoded(
            EntityType::Task,
            OpKind::Resolve,
            &format!(r#"{{"targets":[{}]}}"#, target("body")),
        ),
        "missing field `parents`",
    );
    crate::support::assert_wire_error(
        decoded(EntityType::Task, OpKind::Resolve, r#"{"parents":[]}"#),
        "missing field `targets`",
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
fn a_resolve_with_an_unknown_member_is_corrupt() {
    let json = json("", &[target("body")], None).replacen('{', r#"{"why":"x","#, 1);
    crate::support::assert_wire_error(
        decoded(EntityType::Task, OpKind::Resolve, &json),
        "unknown field `why`",
    );
}

#[test]
fn a_resolve_that_closes_a_conflict_only_names_parts_of_its_own_entity() {
    let mut mixed = [target("body"), target_of(2, "field:status")];
    mixed.sort();
    for targets in [&mixed[..], &[target_of(2, "field:status")]] {
        assert_eq!(
            decoded(EntityType::Task, OpKind::Resolve, &json("", targets, None)),
            wrong("targets", "parts of the item that the change belongs to")
        );
    }
}
