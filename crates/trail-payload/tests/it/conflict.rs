use trail_id::{EntityId, OpId};
use trail_jcs::{Object, Value};
use trail_op::{EntityType, OpKind};
use trail_payload::{Conflict, ConflictKind, Decoded, Error, Part, Payload, Relation, Target};

use crate::support::{decoded, id, payload};

fn op_id(n: u8) -> OpId {
    id(n).parse().unwrap()
}

fn target(entity: u8, part: &str) -> String {
    format!(r#"{{"entity":"{}","part":"{part}"}}"#, id(entity))
}

fn conflict_json(kind: &str, parents: &[u8], targets: &[String], metadata: &str) -> String {
    let parents: Vec<String> = parents.iter().map(|n| format!(r#""{}""#, id(*n))).collect();
    format!(
        r#"{{"kind":"{kind}","parents":[{}],"targets":[{}],"metadata":{metadata}}}"#,
        parents.join(","),
        targets.join(",")
    )
}

fn concurrent(parents: &[u8], targets: &[String]) -> String {
    conflict_json(
        "concurrent",
        parents,
        targets,
        &format!(r#"{{"base":"{}"}}"#, id(9)),
    )
}

fn decoded_conflict(json: &str) -> Result<Decoded, Error> {
    decoded(EntityType::Task, OpKind::Conflict, json)
}

fn wrong(member: &'static str, expected: &'static str) -> Result<Decoded, Error> {
    Err(Error::WrongForm { member, expected })
}

fn sorted_targets() -> [String; 2] {
    let mut targets = [target(1, "body"), target(2, "body")];
    targets.sort();
    targets
}

fn sorted_ids(ns: &[u8]) -> Vec<u8> {
    let mut ids = ns.to_vec();
    ids.sort_by_key(|n| id(*n));
    ids
}

#[test]
fn a_concurrent_conflict_holds_its_parents_target_and_base() {
    let parents = sorted_ids(&[3, 4]);
    let json = concurrent(&parents, &[target(1, "field:status")]);
    assert_eq!(
        payload(EntityType::Task, OpKind::Conflict, &json),
        Payload::Conflict(Conflict {
            kind: ConflictKind::Concurrent { base: op_id(9) },
            parents: parents.iter().map(|n| op_id(*n)).collect(),
            targets: vec![Target {
                entity: id(1).parse::<EntityId>().unwrap(),
                part: Part::Field("status".parse().unwrap())
            }],
        })
    );
}

#[test]
fn every_kind_of_part_can_be_a_target() {
    let peer = id(5);
    for (text, part) in [
        ("body", Part::Body),
        ("placement", Part::Placement),
        (
            &format!("relation:related:{peer}"),
            Part::Relation(Relation {
                relation: "related".parse().unwrap(),
                peer: peer.parse().unwrap(),
            }),
        ),
    ] {
        let json = concurrent(&[3], &[target(1, text)]);
        let Payload::Conflict(conflict) = payload(EntityType::Task, OpKind::Conflict, &json) else {
            panic!("not a conflict");
        };
        assert_eq!(conflict.targets[0].part, part, "{text}");
    }
}

#[test]
fn a_part_that_is_not_one_of_the_four_forms_is_corrupt() {
    let peer = id(5);
    for part in [
        "title",
        "field:Title",
        "field:body",
        "field:",
        "body:x",
        "relation:related",
        "relation:Related:x",
        &format!("relation:related:{peer}:x"),
        "relation:related:k3x9",
        "placement:x",
    ] {
        let json = concurrent(&[3], &[target(1, part)]);
        assert_eq!(
            decoded_conflict(&json),
            wrong("targets", "a non-empty set of targets"),
            "{part}"
        );
    }
}

#[test]
fn a_rule_conflict_holds_the_rule_and_accepts_more_metadata() {
    let json = conflict_json(
        "rule",
        &[3],
        &[target(1, "placement")],
        r#"{"rule":"closed_parent","detail":[1]}"#,
    );
    let Payload::Conflict(conflict) = payload(EntityType::Task, OpKind::Conflict, &json) else {
        panic!("not a conflict");
    };
    assert_eq!(
        conflict.kind,
        ConflictKind::Rule {
            rule: "closed_parent".to_owned()
        }
    );
}

#[test]
fn a_conflict_of_another_kind_keeps_its_metadata_as_data() {
    let json = conflict_json(
        "ordering",
        &[3],
        &sorted_targets(),
        r#"{"anything":[true]}"#,
    );
    let Payload::Conflict(conflict) = payload(EntityType::Task, OpKind::Conflict, &json) else {
        panic!("not a conflict");
    };
    let metadata =
        Object::new([("anything".to_owned(), Value::Array(vec![Value::Bool(true)]))]).unwrap();
    assert_eq!(
        conflict.kind,
        ConflictKind::Other {
            kind: "ordering".parse().unwrap(),
            metadata
        }
    );
    assert_eq!(conflict.targets.len(), 2);
}

#[test]
fn a_conflict_needs_kind_parents_targets_and_metadata() {
    let body = target(1, "body");
    let parents = format!(r#""parents":["{}"]"#, id(3));
    let kind = r#""kind":"ordering""#;
    let targets = format!(r#""targets":[{body}]"#);
    let metadata = r#""metadata":{}"#;
    for (members, missing) in [
        ([parents.as_str(), &targets, metadata], "kind"),
        ([kind, &targets, metadata], "parents"),
        ([kind, parents.as_str(), metadata], "targets"),
        ([kind, parents.as_str(), &targets], "metadata"),
    ] {
        assert_eq!(
            decoded_conflict(&format!("{{{}}}", members.join(","))),
            Err(Error::MissingMember(missing))
        );
    }
}

#[test]
fn a_conflict_kind_that_is_not_a_name_is_corrupt() {
    for kind in ["Concurrent", "", "1x", &format!("a{}", "b".repeat(32))] {
        let json = conflict_json(kind, &[3], &[target(1, "body")], "{}");
        assert_eq!(
            decoded_conflict(&json),
            wrong("kind", "a conflict kind"),
            "{kind}"
        );
    }
    let longest = format!("a{}", "b".repeat(31));
    let json = conflict_json(&longest, &[3], &[target(1, "body")], "{}");
    assert!(matches!(
        decoded_conflict(&json),
        Ok(Decoded::Understood(_))
    ));
}

#[test]
fn conflict_parents_are_a_non_empty_set_of_ids() {
    let sorted = sorted_ids(&[3, 4]);
    let reversed: Vec<u8> = sorted.iter().rev().copied().collect();
    for parents in [vec![], vec![3, 3], reversed] {
        let json = concurrent(&parents, &[target(1, "body")]);
        assert_eq!(
            decoded_conflict(&json),
            wrong("parents", "a non-empty set of IDs"),
            "{parents:?}"
        );
    }
    let json = concurrent(&[3], &[target(1, "body")]).replace(&id(3), "k3x9");
    assert_eq!(
        decoded_conflict(&json),
        wrong("parents", "a non-empty set of IDs")
    );
}

#[test]
fn conflict_targets_are_a_non_empty_set_sorted_by_canonical_bytes() {
    let [first, second] = sorted_targets();
    let kind = |targets: &[String]| conflict_json("ordering", &[3], targets, "{}");
    assert!(matches!(
        decoded_conflict(&kind(&[first.clone(), second.clone()])),
        Ok(Decoded::Understood(_))
    ));
    for targets in [
        vec![],
        vec![second.clone(), first.clone()],
        vec![first.clone(), first.clone()],
    ] {
        assert_eq!(
            decoded_conflict(&kind(&targets)),
            wrong("targets", "a non-empty set of targets"),
        );
    }
    assert_eq!(
        decoded_conflict(&conflict_json("ordering", &[3], &["1".to_owned()], "{}")),
        wrong("targets", "a non-empty set of targets"),
    );
}

#[test]
fn a_concurrent_conflict_has_one_target_and_a_base() {
    assert_eq!(
        decoded_conflict(&concurrent(&[3], &sorted_targets())),
        wrong("targets", "exactly one target")
    );
    assert_eq!(
        decoded_conflict(&conflict_json(
            "concurrent",
            &[3],
            &[target(1, "body")],
            "{}"
        )),
        Err(Error::MissingMember("base"))
    );
    assert_eq!(
        decoded_conflict(&conflict_json(
            "concurrent",
            &[3],
            &[target(1, "body")],
            r#"{"base":"k3x9"}"#
        )),
        wrong("base", "an ID")
    );
}

#[test]
fn a_rule_conflict_needs_a_rule_name() {
    assert_eq!(
        decoded_conflict(&conflict_json("rule", &[3], &[target(1, "body")], "{}")),
        Err(Error::MissingMember("rule"))
    );
    assert_eq!(
        decoded_conflict(&conflict_json(
            "rule",
            &[3],
            &[target(1, "body")],
            r#"{"rule":1}"#
        )),
        wrong("rule", "a string")
    );
}

#[test]
fn conflict_metadata_must_be_an_object() {
    assert_eq!(
        decoded_conflict(&conflict_json("rule", &[3], &[target(1, "body")], "[]")),
        wrong("metadata", "an object")
    );
}

#[test]
fn a_conflict_with_an_unknown_member_is_not_understood() {
    let json = concurrent(&[3], &[target(1, "body")]).replace("{\"base\"", "{\"extra\":1,\"base\"");
    assert_eq!(decoded_conflict(&json), Ok(Decoded::NotUnderstood));
    let json =
        concurrent(&[3], &[target(1, "body")]).replacen("{\"kind\"", "{\"note\":1,\"kind\"", 1);
    assert_eq!(decoded_conflict(&json), Ok(Decoded::NotUnderstood));
    let json = concurrent(&[3], &[target(1, "body")])
        .replace(r#""part":"body""#, r#""part":"body","x":1"#);
    assert_eq!(decoded_conflict(&json), Ok(Decoded::NotUnderstood));
}

#[test]
fn a_concurrent_conflict_targets_a_part_of_its_own_entity() {
    assert_eq!(
        decoded_conflict(&concurrent(&[3], &[target(2, "body")])),
        wrong("targets", "parts of the item that the change belongs to")
    );
}

#[test]
fn a_conflict_of_another_kind_may_target_another_entity() {
    let json = conflict_json("rule", &[3], &[target(2, "body")], r#"{"rule":"r"}"#);
    assert!(matches!(
        decoded_conflict(&json),
        Ok(Decoded::Understood(_))
    ));
}
