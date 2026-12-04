use trail_conflict_detect::{Causality, NotIntroduced};
use trail_id::EntityId;
use trail_op::Record;
use trail_opindex::OpIndex;
use trail_testkit::{append_records, merge_commit, replace_log};

use crate::support::{History, Id, TASKS, merge_made, open};

/// Whether each of `a` and `b` precedes the other, in the histories of `tips`.
pub fn order(
    history: &History,
    index: &mut OpIndex,
    tips: [Id; 2],
    a: &Record,
    b: &Record,
) -> [bool; 2] {
    let causality = index.causality(&history.store, TASKS, tips).unwrap();
    [
        causality.precedes(a, b).unwrap(),
        causality.precedes(b, a).unwrap(),
    ]
}

#[test]
fn a_write_precedes_what_a_later_write_added_on_top_of_it() {
    let history = History::new();
    let create = history.create();
    let task = create.entity();
    let [first, second] = &history.change(task, &["a", "b"])[..] else {
        panic!("two changes");
    };
    let later = history.change(task, &["c"]).remove(0);
    let tips = [history.tip(); 2];
    let mut index = history.index();

    // A commit before another, and two changes of one commit in log order.
    for (a, b) in [
        (&create, first),
        (first, second),
        (&create, &later),
        (second, &later),
    ] {
        assert_eq!(order(&history, &mut index, tips, a, b), [true, false]);
    }
    assert_eq!(
        order(&history, &mut index, tips, first, first),
        [false, false]
    );
}

#[test]
fn two_lines_of_writes_are_concurrent_until_a_write_on_their_merge() {
    let history = History::new();
    let create = history.create();
    let task = create.entity();
    let base = history.tip();
    let left = history.change(task, &["left"]).remove(0);
    let left_tip = history.tip();
    history.reset(base);
    let right = history.change(task, &["right"]).remove(0);
    let right_tip = history.tip();
    let mut index = history.index();

    let tips = [left_tip, right_tip];
    assert_eq!(
        order(&history, &mut index, tips, &left, &right),
        [false, false]
    );
    for side in [&left, &right] {
        assert_eq!(
            order(&history, &mut index, tips, &create, side),
            [true, false]
        );
    }

    merge_commit(|| open(&history.repository), TASKS, left_tip, &[]);
    let after = history.change(task, &["after"]).remove(0);

    // The merge introduced neither side's change again.
    let tips = [history.tip(), right_tip];
    assert_eq!(
        order(&history, &mut index, tips, &left, &right),
        [false, false]
    );
    for side in [&left, &right] {
        assert_eq!(
            order(&history, &mut index, tips, side, &after),
            [true, false]
        );
    }
}

/// Two writes after one another, and two writes beside each other, with the
/// commits that hold them.
struct Forked {
    history: History,
    task: EntityId,
    base: Id,
    left: Record,
    left_tip: Id,
    right: Record,
    right_tip: Id,
}

fn forked() -> Forked {
    let history = History::new();
    let task = history.create().entity();
    let base = history.tip();
    let left = history.change(task, &["left"]).remove(0);
    let left_tip = history.tip();
    history.reset(base);
    let right = history.change(task, &["right"]).remove(0);
    let right_tip = history.tip();
    Forked {
        history,
        task,
        base,
        left,
        left_tip,
        right,
        right_tip,
    }
}

#[test]
fn an_operation_that_two_merges_appended_follows_only_what_precedes_both() {
    let f = forked();
    let only_one_side = f.history.change(f.task, &["more"]).remove(0);
    let both = merge_made(f.task, 10, "merged");
    // One merge on the longer side, and one that never saw the last write.
    let first = merge_commit(
        || open(&f.history.repository),
        TASKS,
        f.left_tip,
        std::slice::from_ref(&both),
    );
    f.history.reset(f.left_tip);
    let second = merge_commit(
        || open(&f.history.repository),
        TASKS,
        f.right_tip,
        std::slice::from_ref(&both),
    );
    let mut index = f.history.index();

    let tips = [first, second];
    assert_eq!(
        order(&f.history, &mut index, tips, &f.right, &both),
        [true, false]
    );
    assert_eq!(
        order(&f.history, &mut index, tips, &only_one_side, &both),
        [false, false]
    );
    // Within one of the histories alone, it does precede.
    assert_eq!(
        order(&f.history, &mut index, [first; 2], &only_one_side, &both),
        [true, false]
    );
}

/// A rewrite that squashed both writes into one commit on `base`.
fn squash(f: &Forked) -> Id {
    f.history.reset(f.base);
    append_records(
        || open(&f.history.repository),
        &[f.left.clone(), f.right.clone()],
    );
    f.history.tip()
}

#[test]
fn a_squash_merged_back_into_its_original_keeps_the_original_order() {
    let f = forked();
    let original = merge_commit(|| open(&f.history.repository), TASKS, f.left_tip, &[]);
    let squashed = squash(&f);
    let mut index = f.history.index();

    let tips = [original, squashed];

    assert_eq!(
        order(&f.history, &mut index, tips, &f.left, &f.right),
        [false, false]
    );
}

#[test]
fn an_adopted_squash_orders_its_operations_by_the_log_alone() {
    let f = forked();
    let mut index = f.history.index();
    // The index holds the originals, which the tips no longer reach.
    order(
        &f.history,
        &mut index,
        [f.left_tip, f.right_tip],
        &f.left,
        &f.right,
    );
    let squashed = squash(&f);

    let [forwards, backwards] = order(&f.history, &mut index, [squashed; 2], &f.left, &f.right);

    let left_first = (f.left.lamport(), f.left.id()) < (f.right.lamport(), f.right.id());
    assert_eq!([forwards, backwards], [left_first, !left_first]);
}

#[test]
fn the_index_refuses_a_change_stored_under_another_item() {
    use std::error::Error;

    let history = History::new();
    let task = history.create();
    let stray = history
        .change(task.entity(), &["For the first task"])
        .remove(0);
    let other = history.create();
    replace_log(
        &open(&history.repository),
        TASKS,
        other.entity(),
        vec![other, stray.clone()],
    );

    let Err(error) = OpIndex::load(history.index_path(), |_| {}, &history.store) else {
        panic!("the index accepted a change under the wrong item");
    };
    assert_eq!(
        error.source().unwrap().to_string(),
        format!("Change {} belongs to another item", stray.id())
    );
}

#[test]
fn asking_about_an_operation_of_neither_history_is_an_error() {
    let f = forked();
    let mut index = f.history.index();
    order(
        &f.history,
        &mut index,
        [f.left_tip, f.right_tip],
        &f.left,
        &f.right,
    );

    let causality = index
        .causality(&f.history.store, TASKS, [f.right_tip; 2])
        .unwrap();

    assert_eq!(
        causality.precedes(&f.right, &f.left),
        Err(NotIntroduced(f.left.id()))
    );
    assert_eq!(
        causality.precedes(&f.left, &f.right),
        Err(NotIntroduced(f.left.id()))
    );
}
