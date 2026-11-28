use trail_id::OpId;
use trail_jcs::Value;
use trail_op::OpKind;
use trail_payload::{ConflictKind, Part};

use crate::support::{Build, Op, create_op};

fn conflict_op(lamport: u64, entity: trail_id::EntityId, parent: OpId) -> Op {
    Op::new(
        OpKind::Conflict,
        lamport,
        &format!(
            r#"{{"kind":"concurrent","metadata":{{"base":"{parent}"}},"parents":["{parent}"],"targets":[{{"entity":"{entity}","part":"field:status"}}]}}"#
        ),
    )
}

fn build_with_conflict() -> (Build, OpId) {
    let mut build = Build::new(create_op("First", None));
    let entity = build.entity();
    let create = build.create_id();
    let conflict = build.add(conflict_op(2, entity, create));
    (build, conflict)
}

#[test]
fn a_conflict_is_open_until_an_operation_names_it_in_resolves() {
    let (mut build, conflict) = build_with_conflict();

    let open = build.project().open_conflicts;
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].id, conflict);
    assert!(matches!(
        open[0].conflict.kind,
        ConflictKind::Concurrent { .. }
    ));
    assert_eq!(
        open[0].conflict.targets[0].part,
        Part::Field("status".parse().unwrap())
    );

    build.add(
        Op::new(OpKind::SetField, 3, r#"{"field":"status","value":"DONE"}"#).resolving(&[conflict]),
    );
    assert!(build.project().open_conflicts.is_empty());
}

#[test]
fn a_conflict_changes_no_part() {
    let (build, _) = build_with_conflict();
    let projection = build.project();

    assert_eq!(
        projection.fields.get(&"status".parse().unwrap()),
        Some(&Value::String("NOT STARTED".to_owned()))
    );
}

#[test]
fn a_resolve_with_a_value_sets_its_part_and_closes_what_it_names() {
    let (mut build, conflict) = build_with_conflict();
    let target = format!(r#"{{"entity":"{}","part":"field:status"}}"#, build.entity());
    build.add(
        Op::new(
            OpKind::Resolve,
            3,
            &format!(r#"{{"parents":[],"targets":[{target}],"value":"COMPLETE"}}"#),
        )
        .resolving(&[conflict]),
    );

    let projection = build.project();
    assert_eq!(
        projection.fields.get(&"status".parse().unwrap()),
        Some(&Value::String("COMPLETE".to_owned()))
    );
    assert!(projection.open_conflicts.is_empty());
}

#[test]
fn a_resolve_without_a_value_closes_conflicts_and_changes_no_part() {
    let (mut build, conflict) = build_with_conflict();
    let target = format!(r#"{{"entity":"{}","part":"field:status"}}"#, build.entity());
    build.add(
        Op::new(
            OpKind::Resolve,
            3,
            &format!(r#"{{"parents":[],"targets":[{target}]}}"#),
        )
        .resolving(&[conflict]),
    );

    let projection = build.project();
    assert_eq!(
        projection.fields.get(&"status".parse().unwrap()),
        Some(&Value::String("NOT STARTED".to_owned()))
    );
    assert!(projection.open_conflicts.is_empty());
}

#[test]
fn a_resolve_that_names_no_conflict_in_resolves_closes_nothing() {
    let (mut build, _) = build_with_conflict();
    let target = format!(r#"{{"entity":"{}","part":"field:status"}}"#, build.entity());
    build.add(Op::new(
        OpKind::Resolve,
        3,
        &format!(r#"{{"parents":[],"targets":[{target}],"value":"COMPLETE"}}"#),
    ));

    assert_eq!(build.project().open_conflicts.len(), 1);
}

#[test]
fn only_the_conflicts_that_are_named_are_closed() {
    let (mut build, first) = build_with_conflict();
    let entity = build.entity();
    let second = build.add(conflict_op(3, entity, first));
    build.add(Op::new(OpKind::SetBody, 4, r#"{"body":"x"}"#).resolving(&[first]));

    let open = build.project().open_conflicts;
    assert_eq!(open.iter().map(|c| c.id).collect::<Vec<_>>(), [second]);
}
