use trail_id::{EntityId, OpId};
use trail_op::Record;

use crate::support::{Members, id};

#[test]
fn a_create_belongs_to_the_log_of_its_own_id() {
    let record = Record::parse(&Members::task_create().bytes()).unwrap();

    assert_eq!(record.entity(), EntityId::from(record.id()));
}

#[test]
fn every_other_operation_belongs_to_the_log_of_its_entity() {
    let members = Members::task_create()
        .set("op", r#""set_body""#)
        .set("entity", format!(r#""{}""#, id(3)));

    let record = Record::parse(&members.bytes()).unwrap();

    assert_eq!(record.entity(), id(3).parse::<EntityId>().unwrap());
}

#[test]
fn the_type_lamport_time_and_resolved_conflicts_are_the_same_for_every_record() {
    let resolved = id(7).parse::<OpId>().unwrap();
    let understood = Members::task_create()
        .set("lamport", "4")
        .set("resolves", format!(r#"["{resolved}"]"#));
    let foreign = understood.clone().set("v", "2");

    for members in [understood, foreign] {
        let record = Record::parse(&members.bytes()).unwrap();

        assert_eq!(record.entity_type(), "task");
        assert_eq!(record.lamport(), 4);
        assert_eq!(record.resolves(), [resolved]);
    }
}
