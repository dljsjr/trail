use trail_id::OpId;
use trail_jcs::{Value, parse};
use trail_op::{CanonicalObject, EntityType, OpKind};
use trail_payload::{
    Conflict, ConflictPart, Create, Payload, Placement, Resolve, Target, TaskLocation, decode,
    encode_concurrent_conflict, encode_create, encode_resolve, encode_set_body, encode_set_field,
};

use crate::support::{id, operation_with_payload};

fn round_trip(kind: OpKind, bytes: CanonicalObject) -> Payload {
    decode(&operation_with_payload(EntityType::Task, kind, bytes)).unwrap()
}

#[test]
fn create_preserves_placement_with_or_without_a_parent() {
    for parent in [None, Some(id(1).parse().unwrap())] {
        let create = Create {
            fields: [("title".parse().unwrap(), Value::String("Task".into()))].into(),
            body: "line 1\nline 2".into(),
            location: Some(TaskLocation::Legacy(Placement {
                kind: if parent.is_some() { "SUBTASK" } else { "TASK" }.into(),
                parent,
                project: id(2).parse().unwrap(),
            })),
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
        location: Some(TaskLocation::Legacy(Placement {
            kind: "TASK".into(),
            parent: None,
            project: id(2).parse().unwrap(),
        })),
    };
    let encoded = encode_create(create.clone()).unwrap();
    assert_eq!(
        encoded.to_bytes().unwrap(),
        format!(
            r#"{{"fields":{{}},"placement":{{"kind":"TASK","project":"{}"}}}}"#,
            id(2)
        )
        .as_bytes()
    );
    assert_eq!(round_trip(OpKind::Create, encoded), Payload::Create(create));
}

#[test]
fn set_field_preserves_null_inside_a_nested_value() {
    let value = parse(br#"{"nested":["name",null]}"#).unwrap();
    let field: trail_payload::FieldName = "field".parse().unwrap();
    let encoded = encode_set_field(field.clone(), value.clone()).unwrap();
    assert_eq!(
        round_trip(OpKind::SetField, encoded),
        Payload::SetField { field, value }
    );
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
fn a_concurrent_conflict_is_written_in_canonical_form_with_its_parents_as_a_set() {
    let [first, second] = ascending([3, 4]);

    let conflict = Conflict {
        base: op_id(1),
        parents: vec![op_id(second), op_id(first)],
        part: ConflictPart::Field("status".parse().unwrap()),
    };
    let encoded = encode_concurrent_conflict(id(1).parse().unwrap(), &conflict).unwrap();

    assert_eq!(
        String::from_utf8(encoded.to_bytes().unwrap()).unwrap(),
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
fn resolve_targets_use_wire_order_not_the_order_of_part_variants() {
    let relation = format!("relation:related:{}", id(3));
    let resolved = Resolve {
        parents: Vec::new(),
        targets: vec![
            target(1, &relation),
            target(1, "field:status"),
            target(1, "body"),
            target(1, &relation),
        ],
    };
    let bytes = encode_resolve(&resolved).unwrap().to_bytes().unwrap();
    let entity = id(1);
    assert_eq!(
        bytes,
        format!(r#"{{"parents":[],"targets":[{{"entity":"{entity}","part":"body"}},{{"entity":"{entity}","part":"field:status"}},{{"entity":"{entity}","part":"{relation}"}}]}}"#).as_bytes()
    );
}

#[test]
fn a_resolve_writes_its_parents_and_targets_as_sets() {
    let [first, second] = ascending([3, 4]);
    let resolve = |parents: Vec<OpId>, targets: Vec<Target>| Resolve { parents, targets };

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
