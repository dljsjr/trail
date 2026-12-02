//! Convergence of merges over random histories (spec 12.10, E12).

use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::TestRunner;
use trail_id::OpId;
use trail_payload::{ConflictKind, Part, PartValue};
use trail_projection::OpenConflict;

use crate::sim::{Judged, Seen, Sim, Values, history, syncs};

/// Once the clones hold the same commit, every part that spec 12.4 finds in
/// conflict over the whole history has an open observation of its heads,
/// unless a writer closed it, and every other part shows the merge rule's
/// value. Whether an older observation is still open on such a part depends on
/// the order of merges once a write returned a part to an earlier value
/// (TRAIL-qfs1), so that is checked only for histories without one.
fn check(sim: &Sim) -> Result<(), TestCaseError> {
    let projection = sim.converged();
    for (part, judged) in sim.judged() {
        let open = sim.open_on(&part);
        match judged {
            Judged::Clean { value } => {
                prop_assert_eq!(projection.value_for(&part), Some(value), "{}", part);
            }
            Judged::Conflicted { heads, base } => {
                if sim.closed_by_a_writer(&heads) {
                    continue;
                }
                prop_assert!(
                    open.iter().any(|open| base_of(open) == base
                        && open
                            .conflict
                            .parents
                            .iter()
                            .copied()
                            .collect::<BTreeSet<_>>()
                            == heads),
                    "{part}: {open:?}"
                );
            }
        }
    }
    Ok(())
}

fn base_of(open: &OpenConflict) -> OpId {
    match open.conflict.kind {
        ConflictKind::Concurrent { base } => base,
        _ => unreachable!("`open_on` gives concurrent conflicts"),
    }
}

/// What a person sees of one part, which must not depend on the order of
/// merges: the value, or the sides of its open conflicts and the base of the
/// observation of all its heads.
#[derive(Debug, PartialEq)]
enum Outcome {
    Clean(PartValue),
    Conflicted {
        sides: BTreeSet<String>,
        base: String,
    },
    ClosedByAWriter,
}

fn outcome(sim: &Sim) -> BTreeMap<Part, Outcome> {
    sim.judged()
        .into_iter()
        .map(|(part, judged)| {
            let outcome = match judged {
                Judged::Clean { value, .. } => Outcome::Clean(value),
                Judged::Conflicted { heads, .. } if sim.closed_by_a_writer(&heads) => {
                    Outcome::ClosedByAWriter
                }
                Judged::Conflicted { base, .. } => {
                    let mut sides = BTreeSet::new();
                    for open in sim.open_on(&part) {
                        let own = sim.text_of(base_of(&open), &part);
                        let values = open.conflict.parents.iter();
                        sides.extend(
                            values
                                .map(|&parent| sim.text_of(parent, &part))
                                .filter(|value| *value != own),
                        );
                    }
                    Outcome::Conflicted {
                        sides,
                        base: sim.text_of(base, &part),
                    }
                }
            };
            (part, outcome)
        })
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn random_histories_converge_on_the_conflicts_that_the_rules_give(steps in history(48)) {
        let mut sim = Sim::new(Values::Any);
        sim.run(&steps);
        sim.converge();

        check(&sim)?;
    }

    /// Spec 12.10 rule 2, for histories in which no write returns a part to
    /// an earlier value.
    #[test]
    fn the_same_writes_merged_in_any_order_give_the_same_conflicts(
        shared in history(32),
        orders in proptest::collection::vec(proptest::collection::vec(syncs(), 0..10), 3),
    ) {
        let mut written = Sim::new(Values::New);
        written.run(&shared);

        let outcomes: Vec<_> = orders
            .iter()
            .map(|order| {
                let mut sim = written.clone();
                sim.run(order);
                sim.converge();
                check(&sim)?;
                for (part, judged) in sim.judged() {
                    if let Judged::Clean { .. } = judged {
                        prop_assert_eq!(sim.open_on(&part), [], "{}", part);
                    }
                }
                Ok(outcome(&sim))
            })
            .collect::<Result<_, TestCaseError>>()?;

        for other in &outcomes[1..] {
            prop_assert_eq!(other, &outcomes[0]);
        }
    }
}

/// What the merges of the histories that the properties draw appended.
fn seen_in(values: Values) -> Seen {
    let mut runner = TestRunner::deterministic();
    let mut total = Seen::default();
    for _ in 0..256 {
        let steps = history(48).new_tree(&mut runner).unwrap().current();
        let mut sim = Sim::new(values);
        sim.run(&steps);
        sim.converge();
        total.conflicts += sim.seen.conflicts;
        total.with_three_sides_or_more += sim.seen.with_three_sides_or_more;
        total.value_resolves += sim.seen.value_resolves;
        total.stale_closings += sim.seen.stale_closings;
    }
    total
}

#[test]
fn the_random_histories_exercise_every_operation_that_a_merge_appends() {
    let any = seen_in(Values::Any);
    let new = seen_in(Values::New);

    assert!(
        any.conflicts > 200
            && any.with_three_sides_or_more > 20
            && any.value_resolves > 20
            && any.stale_closings > 20,
        "{any:?}"
    );
    assert!(
        new.conflicts > 200 && new.with_three_sides_or_more > 20 && new.stale_closings > 20,
        "{new:?}"
    );
}
