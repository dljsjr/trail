use trail_schema::Schema;

use crate::{
    Edge, Refusal, introduced,
    test_task::{Known, id, row, task},
};

#[test]
fn closing_a_parent_probes_only_its_children_until_the_first_open_one() {
    let schema = Schema::format_1();
    let mut changed = task(&schema, 1, "COMPLETE");
    changed.resolution = schema.stored_task_resolution("DONE").cloned();

    let before = Known {
        rows: [1, 2]
            .map(|i| (id(i), Some(row(task(&schema, i, "NOT STARTED")))))
            .into(),
        incoming: vec![(id(1), Edge::Parent, vec![id(2), id(3)])],
    };
    assert_eq!(
        introduced(&schema, &before, &changed),
        Ok(Some(Refusal::OpenSubtask {
            parent: id(1),
            subtask: id(2)
        }))
    );
}

#[test]
fn an_unrelated_edit_does_not_recheck_a_retained_parent() {
    let schema = Schema::format_1();
    let mut changed = task(&schema, 1, "NOT STARTED");
    changed.placement.parent = Some(id(2));
    let before = Known {
        rows: [(id(1), Some(row(changed.clone())))].into(),
        incoming: Vec::new(),
    };

    assert_eq!(introduced(&schema, &before, &changed), Ok(None));
}

#[test]
fn a_self_block_uses_the_proposed_status() {
    let schema = Schema::format_1();
    let blocking = schema.blocker_relation();
    let mut proposed = task(&schema, 1, "NEEDS REVIEW");
    proposed.relations.insert(blocking.clone(), [id(1)].into());
    let mut retained = task(&schema, 1, "COMPLETE");
    retained.resolution = schema.stored_task_resolution("DONE").cloned();
    retained.relations = proposed.relations.clone();
    for (previous, refusal) in [
        (
            task(&schema, 1, "IN PROGRESS"),
            Refusal::OpenBlocker {
                task: id(1),
                blocker: id(1),
            },
        ),
        (
            retained,
            Refusal::ReopenedBlocker {
                task: id(1),
                blocker: id(1),
            },
        ),
    ] {
        let before = Known {
            rows: [(id(1), Some(row(previous)))].into(),
            incoming: vec![(id(1), Edge::Relation(blocking), vec![id(1)])],
        };
        assert_eq!(introduced(&schema, &before, &proposed), Ok(Some(refusal)));
    }
}

#[test]
fn an_added_open_blocker_is_refused_without_checking_retained_links() {
    let schema = Schema::format_1();
    let mut changed = task(&schema, 1, "NEEDS REVIEW");
    let relation = schema.blocker_relation();
    changed.relations.insert(relation.clone(), [id(2)].into());
    let previous = row(changed.clone());
    changed
        .relations
        .insert(relation.clone(), [id(2), id(3)].into());
    let before = Known {
        rows: [
            (id(1), Some(previous)),
            (id(3), Some(row(task(&schema, 3, "IN PROGRESS")))),
        ]
        .into(),
        incoming: Vec::new(),
    };

    assert_eq!(
        introduced(&schema, &before, &changed),
        Ok(Some(Refusal::OpenBlocker {
            task: id(1),
            blocker: id(3)
        }))
    );
}
