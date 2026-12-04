use trail_id::OpId;
use trail_jcs::Value;
use trail_op::OpKind;
use trail_payload::Part;

use crate::support::{Build, Op, create_op};

fn conflict_op(
    lamport: u64,
    entity: trail_id::EntityId,
    base: OpId,
    mut parents: [OpId; 2],
    part: &str,
) -> Op {
    parents.sort();
    let [left, right] = parents;
    Op::new(
        OpKind::Conflict,
        lamport,
        &format!(
            r#"{{"kind":"concurrent","metadata":{{"base":"{base}"}},"parents":["{left}","{right}"],"targets":[{{"entity":"{entity}","part":"{part}"}}]}}"#
        ),
    )
}

fn build_with_conflict() -> (Build, OpId) {
    let mut build = Build::new(create_op("First", None));
    let entity = build.entity();
    let create = build.create_id();
    let left = build.add(Op::new(
        OpKind::SetField,
        2,
        r#"{"field":"status","value":"IN PROGRESS"}"#,
    ));
    let right = build.add(Op::new(
        OpKind::SetField,
        3,
        r#"{"field":"status","value":"REVIEW"}"#,
    ));
    let conflict = build.add(conflict_op(
        4,
        entity,
        create,
        [left, right],
        "field:status",
    ));
    (build, conflict)
}

#[test]
fn a_conflict_is_open_until_an_operation_names_it_in_resolves() {
    let (mut build, conflict) = build_with_conflict();

    let open = build.project().open_conflicts;
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].id, conflict);
    assert!(open[0].targets(&Part::Field("status".parse().unwrap())));

    build.add(
        Op::new(OpKind::SetField, 5, r#"{"field":"status","value":"DONE"}"#).resolving(&[conflict]),
    );
    assert!(build.project().open_conflicts.is_empty());
}

#[test]
fn a_conflict_changes_no_part() {
    let (build, _) = build_with_conflict();
    let projection = build.project();

    assert_eq!(
        projection.fields.get(&"status".parse().unwrap()),
        Some(&Value::String("REVIEW".to_owned()))
    );
}

#[test]
fn a_resolve_with_a_value_sets_its_part_and_closes_what_it_names() {
    let (mut build, conflict) = build_with_conflict();
    let target = format!(r#"{{"entity":"{}","part":"field:status"}}"#, build.entity());
    build.add(
        Op::new(
            OpKind::Resolve,
            5,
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
            5,
            &format!(r#"{{"parents":[],"targets":[{target}]}}"#),
        )
        .resolving(&[conflict]),
    );

    let projection = build.project();
    assert_eq!(
        projection.fields.get(&"status".parse().unwrap()),
        Some(&Value::String("REVIEW".to_owned()))
    );
    assert!(projection.open_conflicts.is_empty());
}

#[test]
fn a_resolve_that_names_no_conflict_in_resolves_closes_nothing() {
    let (mut build, _) = build_with_conflict();
    let target = format!(r#"{{"entity":"{}","part":"field:status"}}"#, build.entity());
    build.add(Op::new(
        OpKind::Resolve,
        5,
        &format!(r#"{{"parents":[],"targets":[{target}],"value":"COMPLETE"}}"#),
    ));

    assert_eq!(build.project().open_conflicts.len(), 1);
}

#[test]
fn only_the_conflicts_that_are_named_are_closed() {
    let (mut build, first) = build_with_conflict();
    let entity = build.entity();
    let left = build.add(Op::new(OpKind::SetBody, 5, r#"{"body":"a"}"#));
    let right = build.add(Op::new(OpKind::SetBody, 5, r#"{"body":"b"}"#));
    let second = build.add(conflict_op(
        6,
        entity,
        build.create_id(),
        [left, right],
        "body",
    ));
    build
        .add(Op::new(OpKind::SetField, 7, r#"{"field":"status","value":"X"}"#).resolving(&[first]));

    let open = build.project().open_conflicts;
    assert_eq!(open.iter().map(|c| c.id).collect::<Vec<_>>(), [second]);
}
