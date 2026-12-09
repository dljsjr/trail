//! Convergence of merges over random histories.

use std::collections::{BTreeMap, BTreeSet};

use hegel::{Database, Phase, PrintableGenerator, TestCase, generators as gs};
use trail_id::OpId;
use trail_log::ObservedConflict;
use trail_payload::{Part, PartValue};

use crate::sim::{Judged, Seen, Sim, Step, history, setting_history, syncs};

/// Once the clones hold the same commit, every part that the merge rule finds in
/// conflict over the whole history has an open observation of its heads,
/// unless a writer closed it, and every other part shows the merge rule's
/// value with no conflict open on it.
fn check(sim: &Sim) {
    let projection = sim.converged();
    for (part, judged) in sim.judged() {
        let open = sim.open_on(&part);
        match judged {
            Judged::Clean { value } => {
                assert_eq!(projection.value_for(&part), value, "{part}");
                assert_eq!(open, [], "{part}");
            }
            Judged::Conflicted { heads, base } => {
                if sim.closed_by_a_writer(&heads) {
                    continue;
                }
                assert!(
                    open.iter().any(|open| base_of(open) == base
                        && open.parents.iter().copied().collect::<BTreeSet<_>>() == heads),
                    "{part}: {open:?}"
                );
            }
        }
    }
}

fn base_of(open: &ObservedConflict) -> OpId {
    open.base_rank.1
}

/// The sides of the conflicts that are open on `part`, each against its own
/// base.
fn open_sides(sim: &Sim, part: &Part) -> BTreeSet<Option<String>> {
    let mut sides = BTreeSet::new();
    for open in sim.open_on(part) {
        let base = sim.text_of(base_of(&open), part);
        let values = open.parents.iter();
        sides.extend(
            values
                .map(|&parent| sim.text_of(parent, part))
                .filter(|value| *value != base),
        );
    }
    sides
}

/// The sides of each part that the merge rule finds in conflict and that no
/// writer closed. Which parts those are, their clean values, and the base of the
/// observation of all heads follow from the writes alone, which `check`
/// compares with every order.
fn conflicted_sides(sim: &Sim) -> BTreeMap<Part, BTreeSet<Option<String>>> {
    sim.judged()
        .into_iter()
        .filter(|(_, judged)| match judged {
            Judged::Clean { .. } => false,
            Judged::Conflicted { heads, .. } => !sim.closed_by_a_writer(heads),
        })
        .map(|(part, _)| {
            let sides = open_sides(sim, &part);
            (part, sides)
        })
        .collect()
}

/// What a clone shows of each part that some operation set, read from the
/// converged log alone, with no rule applied to it: the value where no
/// conflict is open, and otherwise the sides of the open conflicts.
fn shown(sim: &Sim) -> BTreeMap<Part, Result<PartValue, BTreeSet<Option<String>>>> {
    let projection = sim.converged();
    sim.judged()
        .into_keys()
        .map(|part| {
            let shown = if sim.open_on(&part).is_empty() {
                Ok(projection.value_for(&part))
            } else {
                Err(open_sides(sim, &part))
            };
            (part, shown)
        })
        .collect()
}

#[hegel::test]
fn random_histories_converge_on_the_conflicts_that_the_rules_give(tc: TestCase) {
    let steps = tc.draw(history(47));
    let nonce_seed = tc.draw(gs::integers::<u128>());
    let mut sim = Sim::new(nonce_seed);
    sim.run(&steps);
    sim.converge();

    check(&sim);
}

fn sync_orders() -> impl PrintableGenerator<[Vec<Step>; 3]> {
    gs::arrays(gs::vecs(syncs()).max_size(9))
}

/// The same writes merged in any order show the same conflicted parts,
/// sides, and values.
#[hegel::test]
fn the_same_writes_merged_in_any_order_give_the_same_conflicts(tc: TestCase) {
    let shared = tc.draw(history(31));
    let orders = tc.draw(sync_orders());
    let nonce_seed = tc.draw(gs::integers::<u128>());
    let mut written = Sim::new(nonce_seed);
    written.run(&shared);

    let [first, second, third] = orders.map(|order| {
        let mut sim = written.clone();
        sim.run(&order);
        sim.converge();
        check(&sim);
        conflicted_sides(&sim)
    });

    assert_eq!(second, first);
    assert_eq!(third, first);
}

/// The clones show the same state in any order, as read from the logs alone
/// with no merge rule applied to compare them. A writer's close without a
/// value can leave an older observation open in one order only, so these
/// histories have none.
#[hegel::test]
fn the_same_values_merged_in_any_order_show_the_same_state(tc: TestCase) {
    let shared = tc.draw(setting_history(31));
    let orders = tc.draw(sync_orders());
    let nonce_seed = tc.draw(gs::integers::<u128>());
    let mut written = Sim::new(nonce_seed);
    written.run(&shared);

    let [first, second, third] = orders.map(|order| {
        let mut sim = written.clone();
        sim.run(&order);
        sim.converge();
        shown(&sim)
    });

    assert_eq!(second, first);
    assert_eq!(third, first);
}

const A: usize = 0;
const B: usize = 1;
const C: usize = 2;

/// Converges `sim` and checks that the status ends as `value` with no
/// conflict open on it.
fn ends_clean(mut sim: Sim, value: &str) {
    sim.converge();
    let status: Part = "field:status".parse().unwrap();
    assert_eq!(sim.open_on(&status), []);
    assert_eq!(
        shown(&sim)[&status],
        Ok(PartValue::Field(Some(trail_jcs::Value::String(
            value.into()
        ))))
    );
}

/// TRAIL-qfs1, S1: a conflict seen before a side went back to the base.
#[test]
fn a_return_to_the_base_gives_the_same_state_in_either_order_of_merges() {
    let mut written = Sim::new(0);
    written.set_status(A, "done");
    written.share(A);
    written.share(B);
    written.set_status(A, "todo");
    written.set_status(B, "doing");
    written.set_status(C, "doing");
    written.set_status(C, "todo");

    for first_two in [[A, B], [A, C]] {
        let mut sim = written.clone();
        for host in first_two {
            sim.share(host);
        }

        ends_clean(sim, "doing");
    }
}

/// TRAIL-qfs1, S2: two merge-made values, one given for each of the sides
/// that went back to the base, would be heads that disagree.
#[test]
fn merge_made_values_never_conflict_with_each_other() {
    let mut written = Sim::new(0);
    written.set_status(B, "done");
    written.share(B);
    for _ in 0..3 {
        written.set_status(A, "todo");
    }
    written.set_status(B, "doing");

    let one_by_one = [
        Step::Sync { host: A, hub: 1 },
        Step::Sync { host: B, hub: 1 },
    ];
    for order in [&one_by_one[..], &[]] {
        let mut sim = written.clone();
        sim.run(order);

        ends_clean(sim, "doing");
    }
}

/// What the merges of the histories that the properties draw appended.
#[hegel::standalone_function(
    test_cases = 256,
    seed = Some(4),
    derandomize = false,
    database = Database::Disabled,
    phases = [Phase::Generate],
)]
fn collect_seen(tc: TestCase, total: &mut Seen) {
    let steps = tc.draw(history(47));
    let mut sim = Sim::new(0);
    sim.run(&steps);
    sim.converge();

    total.conflicts += sim.seen.conflicts;
    total.with_three_sides_or_more += sim.seen.with_three_sides_or_more;
    total.set_fields += sim.seen.set_fields;
    total.unset_fields += sim.seen.unset_fields;
    total.stale_closings += sim.seen.stale_closings;
}

#[test]
fn the_random_histories_exercise_every_operation_that_a_merge_appends() {
    let mut seen = Seen::default();
    collect_seen(&mut seen);

    assert!(
        seen.conflicts > 200
            && seen.with_three_sides_or_more > 20
            && seen.set_fields > 20
            && seen.unset_fields > 0
            && seen.stale_closings > 20,
        "{seen:?}"
    );
}
