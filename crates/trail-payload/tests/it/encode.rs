use trail_id::OpId;
use trail_jcs::{Value, parse};
use trail_op::{CanonicalObject, EntityType, OpKind};
use trail_payload::{
    Assignment, Conflict, ConflictPart, Create, Payload, Placement, Resolution, Resolve, Target,
    decode, encode_concurrent_conflict, encode_create, encode_resolve, encode_set_body,
    encode_set_field,
};

use crate::support::{id, operation};

fn round_trip(kind: OpKind, bytes: CanonicalObject) -> Payload {
    let mut operation = operation(EntityType::Task, kind, "{}");
    operation.payload = bytes;
    decode(&operation).unwrap()
}

#[test]
fn create_preserves_placement_with_or_without_a_parent() {
    for parent in [None, Some(id(1).parse().unwrap())] {
        let create = Create {
            fields: [("title".parse().unwrap(), Value::String("Task".into()))].into(),
            body: "line 1\nline 2".into(),
            placement: Some(Placement {
                kind: if parent.is_some() { "SUBTASK" } else { "TASK" }.into(),
                parent,
                project: id(2).parse().unwrap(),
            }),
        };

        let encoded = encode_create(create.clone()).unwrap();
        assert_eq!(round_trip(OpKind::Create, encoded), Payload::Create(create));
    }
}

#[test]
fn a_task_create_without_a_parent_omits_the_parent_member() {
    let create = Create {
        fields: Default::default(),
        body: String::new(),
        placement: Some(Placement {
            kind: "TASK".into(),
            parent: None,
            project: id(2).parse().unwrap(),
        }),
    };
    let encoded = encode_create(create.clone()).unwrap();
    assert_eq!(
        encoded.as_bytes(),
        format!(
            r#"{{"fields":{{}},"placement":{{"kind":"TASK","project":"{}"}}}}"#,
            id(2)
        )
        .as_bytes()
    );
    assert_eq!(round_trip(OpKind::Create, encoded), Payload::Create(create));
}

#[test]
fn set_field_preserves_a_nested_value_or_null() {
    for value in [parse(br#"{"nested":["name",true]}"#).unwrap(), Value::Null] {
        let field: trail_payload::FieldName = "field".parse().unwrap();
        let encoded = encode_set_field(field.clone(), value.clone()).unwrap();
        assert_eq!(
            round_trip(OpKind::SetField, encoded),
            Payload::SetField { field, value }
        );
    }
}

#[test]
fn set_body_preserves_an_empty_or_multiline_body() {
    for body in ["", "a\nβ\n"] {
        let encoded = encode_set_body(body.into()).unwrap();
        assert_eq!(
            round_trip(OpKind::SetBody, encoded),
            Payload::SetBody(body.into())
        );
    }
}

fn op_id(n: u8) -> OpId {
    id(n).parse().unwrap()
}

fn target(entity: u8, part: &str) -> Target {
    Target {
        entity: id(entity).parse().unwrap(),
        part: part.parse().unwrap(),
    }
}

fn ascending(ns: [u8; 2]) -> [u8; 2] {
    let mut ns = ns;
    ns.sort_by_key(|n| id(*n));
    ns
}

#[test]
fn a_concurrent_conflict_is_written_as_in_spec_a_2_with_its_parents_as_a_set() {
    let [first, second] = ascending([3, 4]);

    let conflict = Conflict {
        base: op_id(1),
        parents: vec![op_id(second), op_id(first)],
        part: ConflictPart::Field("status".parse().unwrap()),
    };
    let encoded = encode_concurrent_conflict(id(1).parse().unwrap(), &conflict).unwrap();

    assert_eq!(
        String::from_utf8(encoded.as_bytes().to_vec()).unwrap(),
        format!(
            r#"{{"kind":"concurrent","metadata":{{"base":"{base}"}},"parents":["{}","{}"],"targets":[{{"entity":"{base}","part":"field:status"}}]}}"#,
            id(first),
            id(second),
            base = id(1),
        )
    );
    assert_eq!(
        round_trip(OpKind::Conflict, encoded),
        Payload::Conflict(Conflict {
            parents: vec![op_id(first), op_id(second)],
            ..conflict
        })
    );
}

#[test]
fn a_resolve_with_a_value_targets_the_part_that_the_value_sets() {
    for assignment in [
        Assignment::Body("merged".to_owned()),
        Assignment::Field {
            field: "assignee".parse().unwrap(),
            value: Value::Null,
        },
    ] {
        let resolve = Resolve {
            parents: vec![op_id(3)],
            resolution: Resolution::Sets {
                entity: id(1).parse().unwrap(),
                assignment,
            },
        };

        let encoded = encode_resolve(&resolve).unwrap();

        assert_eq!(
            round_trip(OpKind::Resolve, encoded),
            Payload::Resolve(resolve)
        );
    }
}

#[test]
fn a_resolve_without_a_value_writes_its_parents_and_targets_as_sets() {
    let [first, second] = ascending([3, 4]);
    let resolve = |parents: Vec<OpId>, targets: Vec<Target>| Resolve {
        parents,
        resolution: Resolution::Closes(targets),
    };

    let encoded = encode_resolve(&resolve(
        vec![op_id(second), op_id(first)],
        vec![target(1, "field:status"), target(1, "body")],
    ))
    .unwrap();

    assert_eq!(
        round_trip(OpKind::Resolve, encoded),
        Payload::Resolve(resolve(
            vec![op_id(first), op_id(second)],
            vec![target(1, "body"), target(1, "field:status")],
        ))
    );
    let nothing_observed = resolve(vec![], vec![target(1, "body")]);
    assert_eq!(
        round_trip(OpKind::Resolve, encode_resolve(&nothing_observed).unwrap()),
        Payload::Resolve(nothing_observed)
    );
}
