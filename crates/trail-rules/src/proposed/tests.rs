use trail_schema::Schema;

use crate::{
    Destination, Edge, Refusal, introduced, plan_move,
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
        introduced(&schema, &before, &before, &changed),
        Ok(Some(Refusal::OpenSubtask {
            parent: id(1),
            subtask: id(2)
        }))
    );
}

#[test]
fn completing_a_demoted_parent_does_not_check_children_carried_away() {
    let schema = Schema::format_1();
    let before = Known {
        rows: [(id(1), Some(row(task(&schema, 1, "NOT STARTED"))))].into(),
        incoming: vec![(id(1), Edge::Parent, vec![id(2)])],
    };
    let mut changed = task(&schema, 1, "COMPLETE");
    changed.parent = id(3);
    changed.resolution = schema.stored_task_resolution("DONE").cloned();
    let after = Known {
        rows: Default::default(),
        incoming: vec![(id(1), Edge::Parent, vec![])],
    };

    assert_eq!(introduced(&schema, &before, &after, &changed), Ok(None));
}

#[test]
fn an_open_child_carried_to_a_complete_parent_refuses_the_batch() {
    let schema = Schema::format_1();
    let mut carried = task(&schema, 2, "NOT STARTED");
    carried.parent = id(1);
    let before = Known {
        rows: [(id(2), Some(row(carried.clone())))].into(),
        incoming: vec![],
    };
    let after = Known {
        rows: [(id(3), Some(row(task(&schema, 3, "COMPLETE"))))].into(),
        incoming: vec![],
    };
    carried.parent = id(3);

    assert_eq!(
        introduced(&schema, &before, &after, &carried),
        Ok(Some(Refusal::ClosedParent {
            parent: id(3),
            subtask: id(2)
        }))
    );
}

#[test]
fn moving_under_a_task_carries_direct_subtasks_but_not_moving_to_a_project() {
    let schema = Schema::format_1();
    let before = Known {
        rows: [1, 3]
            .map(|n| (id(n), Some(row(task(&schema, n, "NOT STARTED")))))
            .into(),
        incoming: vec![(id(1), Edge::Parent, vec![id(2), id(4)])],
    };

    assert_eq!(
        plan_move(&before, id(1), Destination::Task(id(3))),
        Ok(Ok(vec![id(1), id(2), id(4)]))
    );
    assert_eq!(
        plan_move(&before, id(1), Destination::Project(id(5))),
        Ok(Ok(vec![id(1)]))
    );
}

#[test]
fn a_move_refuses_the_task_itself_or_a_subtask_as_parent() {
    let schema = Schema::format_1();
    let mut child = task(&schema, 2, "NOT STARTED");
    child.parent = id(3);
    let before = Known {
        rows: [(id(2), Some(row(child)))].into(),
        incoming: vec![],
    };

    assert_eq!(
        plan_move(&before, id(1), Destination::Task(id(1))),
        Ok(Err(Refusal::OwnParent { task: id(1) }))
    );
    assert_eq!(
        plan_move(&before, id(1), Destination::Task(id(2))),
        Ok(Err(Refusal::NestedSubtask {
            task: id(1),
            parent: id(2)
        }))
    );
}

#[test]
fn an_unrelated_edit_does_not_recheck_a_retained_parent() {
    let schema = Schema::format_1();
    let mut changed = task(&schema, 1, "NOT STARTED");
    changed.parent = id(2);
    let before = Known {
        rows: [(id(1), Some(row(changed.clone())))].into(),
        incoming: Vec::new(),
    };

    assert_eq!(introduced(&schema, &before, &before, &changed), Ok(None));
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
            rows: [(id(1), Some(row(previous))), (id(0), None)].into(),
            incoming: vec![(id(1), Edge::Relation(blocking), vec![id(1)])],
        };
        assert_eq!(
            introduced(&schema, &before, &before, &proposed),
            Ok(Some(refusal))
        );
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
            (id(0), None),
        ]
        .into(),
        incoming: Vec::new(),
    };

    assert_eq!(
        introduced(&schema, &before, &before, &changed),
        Ok(Some(Refusal::OpenBlocker {
            task: id(1),
            blocker: id(3)
        }))
    );
}
