use trail_conflict_view::{ConflictSides, ConflictView, conflicts};
use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_log::Sides;
use trail_op::{OpKind, Record};
use trail_testkit::projection::project;

use crate::support::{create, log, record, target};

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

fn text(value: &str) -> Value {
    Value::String(value.to_owned())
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
    let expected = [ConflictView::Field {
        name: "priority".parse().unwrap(),
        values: ConflictSides {
            ids: ids.to_vec(),
            base: Some(text("B")),
            sides: Sides {
                first: Some(text("B")),
                second: Some(text("Y")),
                rest: vec![Some(text("Z"))],
            },
        },
    }];
    let records = [
        first, early_base, late_base, side_y, side_b, side_z, early, late,
    ];
    for records in [records.to_vec(), records.into_iter().rev().collect()] {
        let log = log(records);
        let view = conflicts(&project(&log).open_conflicts);
        assert_eq!(view, expected);
    }
}

#[test]
fn a_conflict_reads_its_named_values_skipping_base_equal_and_duplicate_parents() {
    let first = create();
    let item = first.entity();
    let low = setter(item, 2, r#""LOW""#);
    let another_low = setter(item, 3, r#""LOW""#);
    let empty = record(
        Some(item),
        OpKind::UnsetField,
        2,
        r#"{"field":"priority"}"#,
        vec![],
    );
    let high = setter(item, 3, r#""HIGH""#);
    let conflict = observation(
        item,
        4,
        "field:priority",
        first.id(),
        &[&another_low, &empty, &high, &low],
    );

    let id = conflict.id();
    let log = log([first, low, another_low, high, empty, conflict]);
    let view = conflicts(&project(&log).open_conflicts);

    assert_eq!(
        view,
        [ConflictView::Field {
            name: "priority".parse().unwrap(),
            values: ConflictSides {
                ids: vec![id],
                base: None,
                sides: Sides {
                    first: Some(text("HIGH")),
                    second: Some(text("LOW")),
                    rest: vec![]
                }
            },
        }]
    );
}
