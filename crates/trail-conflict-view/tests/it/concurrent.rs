use trail_conflict_view::{ConflictView, Error, Note, NoteKind, conflicts};
use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_op::{OpKind, Record};
use trail_payload::PartValue;
use trail_projection::project;

use crate::support::{PROJECT, create, log, record, target};

fn setter(item: EntityId, lamport: u64, value: &str) -> Record {
    record(
        Some(item),
        OpKind::SetField,
        lamport,
        &format!(r#"{{"field":"priority","value":{value}}}"#),
        vec![],
    )
}

fn observation(
    item: EntityId,
    lamport: u64,
    part: &str,
    base: OpId,
    parents: &[&Record],
) -> Record {
    let mut ids: Vec<_> = parents.iter().map(|record| record.id()).collect();
    ids.sort();
    let parents = ids
        .into_iter()
        .map(|id| format!(r#""{id}""#))
        .collect::<Vec<_>>()
        .join(",");
    let target = target(item, part);
    record(
        Some(item),
        OpKind::Conflict,
        lamport,
        &format!(
            r#"{{"kind":"concurrent","metadata":{{"base":"{base}"}},"parents":[{parents}],"targets":[{target}]}}"#
        ),
        vec![],
    )
}

fn text(value: &str) -> PartValue {
    PartValue::Field(Value::String(value.to_owned()))
}

#[test]
fn a_concurrent_conflict_on_an_unshown_part_is_a_note() {
    let first = create();
    let item = first.entity();
    let relation = record(
        Some(item),
        OpKind::AddRelation,
        2,
        &format!(r#"{{"relation":"related","peer":"{PROJECT}"}}"#),
        vec![],
    );
    let conflict = observation(
        item,
        3,
        &format!("relation:related:{PROJECT}"),
        first.id(),
        &[&relation],
    );
    let expected = ConflictView::Note(Note {
        id: conflict.id(),
        kind: NoteKind::Concurrent,
    });
    let log = log([first, relation, conflict]);

    assert_eq!(
        conflicts(&log, &project(&log).open_conflicts).unwrap()[&item],
        [expected]
    );
}

#[test]
fn a_recorded_conflict_without_two_distinct_nonbase_values_is_damaged_data() {
    let first = create();
    let item = first.entity();
    let one = setter(item, 2, r#""HIGH""#);
    let equal = setter(item, 3, r#""HIGH""#);
    let conflict = observation(item, 4, "field:priority", first.id(), &[&one, &equal]);
    let expected = Error::TooFewSides {
        conflict: conflict.id(),
        part: "field:priority".parse().unwrap(),
    };
    let log = log([first, one, equal, conflict]);

    assert_eq!(
        conflicts(&log, &project(&log).open_conflicts),
        Err(expected)
    );
}

#[test]
fn a_named_change_that_does_not_set_the_part_is_damaged_data() {
    let first = create();
    let item = first.entity();
    let wrong = record(
        Some(item),
        OpKind::SetBody,
        2,
        r#"{"body":"Wrong part"}"#,
        vec![],
    );
    let conflict = observation(item, 3, "field:priority", first.id(), &[&wrong]);
    let expected = Error::NoPartValue {
        conflict: conflict.id(),
        change: wrong.id(),
        part: "field:priority".parse().unwrap(),
    };
    let log = log([first, wrong, conflict]);

    assert_eq!(
        conflicts(&log, &project(&log).open_conflicts),
        Err(expected)
    );
}

#[test]
fn a_parent_or_base_this_version_cannot_read_becomes_a_concurrent_note() {
    let first = create();
    let item = first.entity();
    let side = setter(item, 2, r#""HIGH""#);
    let foreign = setter(item, 2, r#""LOW""#);
    let version2 = std::str::from_utf8(foreign.as_bytes())
        .unwrap()
        .replacen(r#""v":1"#, r#""v":2"#, 1);
    let foreign = Record::parse(version2.as_bytes()).unwrap();
    for (base, parents) in [
        (first.id(), vec![&side, &foreign]),
        (foreign.id(), vec![&side]),
    ] {
        let conflict = observation(item, 3, "field:priority", base, &parents);
        let expected = ConflictView::Note(Note {
            id: conflict.id(),
            kind: NoteKind::Concurrent,
        });
        let log = log([first.clone(), side.clone(), foreign.clone(), conflict]);
        assert_eq!(
            conflicts(&log, &project(&log).open_conflicts).unwrap()[&item],
            [expected]
        );
    }
}

#[test]
fn one_block_unites_observations_against_their_own_bases_and_uses_the_newest_base() {
    let first = create();
    let item = first.entity();
    let early_base = setter(item, 2, r#""A""#);
    let late_base = setter(item, 3, r#""B""#);
    let side_b = setter(item, 6, r#""B""#);
    let side_y = setter(item, 4, r#""Y""#);
    let side_z = setter(item, 5, r#""Z""#);
    let early = observation(
        item,
        6,
        "field:priority",
        late_base.id(),
        &[&side_y, &side_z],
    );
    let late = observation(
        item,
        7,
        "field:priority",
        early_base.id(),
        &[&side_b, &side_y],
    );
    let mut ids = [early.id(), late.id()];
    ids.sort();
    let expected = [ConflictView::Concurrent {
        part: "field:priority".parse().unwrap(),
        ids: ids.to_vec(),
        base: text("B"),
        sides: vec![text("B"), text("Y"), text("Z")],
    }];
    let records = [
        first, early_base, late_base, side_y, side_b, side_z, early, late,
    ];
    for records in [records.to_vec(), records.into_iter().rev().collect()] {
        let log = log(records);
        let view = conflicts(&log, &project(&log).open_conflicts).unwrap();
        assert_eq!(view[&item], expected);
    }
}

#[test]
fn a_conflict_reads_its_named_values_skipping_base_equal_and_duplicate_parents() {
    let first = create();
    let item = first.entity();
    let low = setter(item, 2, r#""LOW""#);
    let another_low = setter(item, 3, r#""LOW""#);
    let empty = setter(item, 2, "null");
    let target = target(item, "field:priority");
    let high = record(
        Some(item),
        OpKind::Resolve,
        3,
        &format!(
            r#"{{"parents":["{}"],"targets":[{target}],"value":"HIGH"}}"#,
            first.id()
        ),
        vec![],
    );
    let conflict = observation(
        item,
        4,
        "field:priority",
        first.id(),
        &[&another_low, &empty, &high, &low],
    );

    let id = conflict.id();
    let log = log([first, low, another_low, high, empty, conflict]);
    let view = conflicts(&log, &project(&log).open_conflicts).unwrap();

    assert_eq!(
        view[&item],
        [ConflictView::Concurrent {
            part: "field:priority".parse().unwrap(),
            ids: vec![id],
            base: PartValue::Field(Value::Null),
            sides: vec![text("HIGH"), text("LOW")],
        }]
    );
}
