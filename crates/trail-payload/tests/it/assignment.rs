use trail_jcs::Value;
use trail_op::{EntityType, OpKind};
use trail_payload::{Assignment, Placement, Relation};

use crate::support::{id, payload};

fn assignment_of(entity_type: EntityType, kind: OpKind, json: &str) -> Option<Assignment> {
    payload(entity_type, kind, json).assignment()
}

fn relation() -> Relation {
    Relation {
        relation: "related".parse().unwrap(),
        peer: id(4).parse().unwrap(),
    }
}

#[test]
fn the_operations_that_set_a_part_give_the_assignment_of_spec_4_8() {
    let relation_json = format!(r#"{{"relation":"related","peer":"{}"}}"#, id(4));
    let placement_json = format!(r#"{{"kind":"TASK","parent":null,"project":"{}"}}"#, id(2));
    assert_eq!(
        assignment_of(
            EntityType::Task,
            OpKind::SetField,
            r#"{"field":"status","value":"X"}"#
        ),
        Some(Assignment::Field {
            field: "status".parse().unwrap(),
            value: Value::String("X".to_owned())
        })
    );
    assert_eq!(
        assignment_of(EntityType::Task, OpKind::SetBody, r#"{"body":"b"}"#),
        Some(Assignment::Body("b".to_owned()))
    );
    assert_eq!(
        assignment_of(EntityType::Task, OpKind::AddRelation, &relation_json),
        Some(Assignment::Relation {
            relation: relation(),
            held: true
        })
    );
    assert_eq!(
        assignment_of(EntityType::Task, OpKind::RemoveRelation, &relation_json),
        Some(Assignment::Relation {
            relation: relation(),
            held: false
        })
    );
    assert_eq!(
        assignment_of(
            EntityType::Task,
            OpKind::Move,
            &format!(r#"{{"placement":{placement_json}}}"#)
        ),
        Some(Assignment::Placement(Placement {
            kind: "TASK".to_owned(),
            parent: None,
            project: id(2).parse().unwrap()
        }))
    );
    assert_eq!(
        assignment_of(
            EntityType::Task,
            OpKind::Resolve,
            &format!(
                r#"{{"parents":[],"targets":[{{"entity":"{}","part":"body"}}],"value":"b"}}"#,
                id(1)
            )
        ),
        Some(Assignment::Body("b".to_owned()))
    );
}

#[test]
fn the_operations_that_set_no_part_give_none() {
    assert_eq!(
        assignment_of(EntityType::Identity, OpKind::Create, r#"{"fields":{}}"#),
        None
    );
    let closes = format!(
        r#"{{"parents":[],"targets":[{{"entity":"{}","part":"body"}}]}}"#,
        id(1)
    );
    assert_eq!(
        assignment_of(EntityType::Task, OpKind::Resolve, &closes),
        None
    );
    let conflict = format!(
        r#"{{"kind":"ordering","parents":["{}"],"targets":[{{"entity":"{}","part":"body"}}],"metadata":{{}}}}"#,
        id(3),
        id(1)
    );
    assert_eq!(
        assignment_of(EntityType::Task, OpKind::Conflict, &conflict),
        None
    );
}

#[test]
fn an_assignment_names_the_part_that_it_sets() {
    for (assignment, part) in [
        (
            Assignment::Field {
                field: "status".parse().unwrap(),
                value: Value::Null,
            },
            "field:status".to_owned(),
        ),
        (Assignment::Body(String::new()), "body".to_owned()),
        (
            Assignment::Relation {
                relation: relation(),
                held: false,
            },
            format!("relation:related:{}", id(4)),
        ),
        (
            Assignment::Placement(Placement {
                kind: "TASK".to_owned(),
                parent: None,
                project: id(2).parse().unwrap(),
            }),
            "placement".to_owned(),
        ),
    ] {
        assert_eq!(assignment.part().to_string(), part);
    }
}
