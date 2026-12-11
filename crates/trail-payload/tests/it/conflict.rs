use trail_id::OpId;
use trail_op::{EntityType, OpKind};
use trail_payload::{Conflict, ConflictPart, Error, Payload};

use crate::support::{assert_wire_error, decoded, id};

fn op_id(n: u8) -> OpId {
    id(n).parse().unwrap()
}

fn target(entity: u8, part: &str) -> String {
    format!(r#"{{"entity":"{}","part":"{part}"}}"#, id(entity))
}

fn conflict(parents: &[u8], targets: &[String]) -> String {
    let parents: Vec<_> = parents.iter().map(|n| format!(r#""{}""#, id(*n))).collect();
    format!(
        r#"{{"kind":"concurrent","parents":[{}],"targets":[{}],"metadata":{{"base":"{}"}}}}"#,
        parents.join(","),
        targets.join(","),
        id(9)
    )
}

fn read(json: &str) -> Result<Payload, Error> {
    decoded(EntityType::Task, OpKind::Conflict, json)
}

fn wrong(member: &'static str, expected: &'static str) -> Result<Payload, Error> {
    Err(Error::WrongForm { member, expected })
}

#[test]
fn a_concurrent_conflict_holds_its_parents_part_and_base() {
    let mut parents = [3, 4];
    parents.sort_by_key(|n| id(*n));
    for (part, expected) in [
        ("body", ConflictPart::Body),
        (
            "field:status",
            ConflictPart::Field("status".parse().unwrap()),
        ),
    ] {
        assert_eq!(
            read(&conflict(&parents, &[target(1, part)])),
            Ok(Payload::Conflict(Conflict {
                base: op_id(9),
                parents: parents.map(op_id).to_vec(),
                part: expected,
            }))
        );
    }
}

#[test]
fn a_concurrent_conflict_on_a_relation_is_corrupt() {
    let part = format!("relation:related:{}", id(5));
    assert_eq!(
        read(&conflict(&[3], &[target(1, &part)])),
        wrong("targets", "a field, the body, or the parent")
    );
}

#[test]
fn a_conflict_kind_other_than_concurrent_is_corrupt() {
    let concurrent = conflict(&[3], &[target(1, "body")]);
    for kind in ["rule", "future", ""] {
        let json = concurrent.replace("concurrent", kind);
        assert_wire_error(read(&json), "Expected `concurrent` as the conflict kind");
    }
    assert_wire_error(
        read(&concurrent.replace(r#""concurrent""#, "1")),
        "expected a string",
    );
}

#[test]
fn a_conflict_kind_must_be_a_string_not_an_enum_object() {
    let concurrent = conflict(&[3], &[target(1, "body")]);
    assert_wire_error(
        read(&concurrent.replace(r#""concurrent""#, r#"{"concurrent":null}"#)),
        "expected a string",
    );
}

#[test]
fn a_conflict_requires_its_kind_parents_targets_metadata_and_base() {
    let json = conflict(&[3], &[target(1, "body")]);
    let mut object: std::collections::BTreeMap<String, Value> = as_map(&json);
    for name in ["kind", "parents", "targets", "metadata"] {
        let value = object.remove(name).unwrap();
        assert_wire_error(read(&text(&object)), &format!("missing field `{name}`"));
        object.insert(name.to_owned(), value);
    }
    assert_wire_error(
        read(&json.replace(&format!(r#"{{"base":"{}"}}"#, id(9)), "{}")),
        "missing field `base`",
    );
    assert_wire_error(
        read(&json.replace(&format!(r#"{{"base":"{}"}}"#, id(9)), "1")),
        "expected a JSON object",
    );
    assert_eq!(
        read(&json.replace(&id(9), "invalid")),
        wrong("base", "an ID")
    );
}

#[test]
fn the_metadata_and_targets_of_a_conflict_must_be_objects_not_sequences() {
    let target = target(1, "body");
    let original = conflict(&[3], std::slice::from_ref(&target));
    let base = id(9);
    assert!(
        read(&original.replace(
            &format!(r#"{{"base":"{base}"}}"#),
            &format!(r#"["{base}"]"#)
        ))
        .is_err()
    );
    let entity = id(1);
    assert!(read(&original.replace(&target, &format!(r#"["{entity}","body"]"#))).is_err());
}

#[test]
fn conflict_parents_are_a_non_empty_set_of_ids() {
    let mut reversed = [3, 4];
    reversed.sort_by_key(|n| std::cmp::Reverse(id(*n)));
    for parents in [&[][..], &[3, 3], &reversed] {
        assert_eq!(
            read(&conflict(parents, &[target(1, "body")])),
            wrong("parents", "a non-empty set of IDs")
        );
    }
}

#[test]
fn a_concurrent_conflict_names_one_part_in_its_own_entity() {
    for part in ["placement", "field:", "field:project", "other"] {
        assert_eq!(
            read(&conflict(&[3], &[target(1, part)])),
            wrong("targets", "a non-empty set of targets"),
            "{part}"
        );
    }
    assert_eq!(
        read(&conflict(&[3], &[])),
        wrong("targets", "a non-empty set of targets")
    );
    assert_eq!(
        read(&conflict(
            &[3],
            &[target(1, "body"), target(1, "field:status")]
        )),
        wrong("targets", "exactly one target")
    );
    assert_eq!(
        read(&conflict(&[3], &[target(2, "body")])),
        wrong("targets", "parts of the item that the change belongs to")
    );
}

#[test]
fn an_unknown_member_in_a_conflict_or_its_metadata_or_target_is_corrupt() {
    let json = conflict(&[3], &[target(1, "body")]);
    for (key, extended) in [
        ("extra", json.replace("{\"base\"", "{\"extra\":1,\"base\"")),
        (
            "note",
            json.replacen("{\"kind\"", "{\"note\":1,\"kind\"", 1),
        ),
        (
            "x",
            json.replace(r#""part":"body""#, r#""part":"body","x":1"#),
        ),
    ] {
        assert_wire_error(read(&extended), &format!("unknown field `{key}`"));
    }
}

use trail_jcs::{Object, Value, canonicalize_object, parse};

fn as_map(json: &str) -> std::collections::BTreeMap<String, Value> {
    let Value::Object(object) = parse(json.as_bytes()).unwrap() else {
        panic!("fixture is an object")
    };
    object
        .iter()
        .map(|(name, value)| (name.to_owned(), value.clone()))
        .collect()
}

fn text(map: &std::collections::BTreeMap<String, Value>) -> String {
    String::from_utf8(canonicalize_object(&Object::new(map.clone()).unwrap()).unwrap()).unwrap()
}
