use std::{collections::BTreeMap, convert::Infallible};

use hegel::{TestCase, generators as gs};

use crate::test_task::id;

mod oracle;

use super::*;

struct Board(BTreeMap<EntityId, RuleRow>);

impl Query for Board {
    type Error = Infallible;

    fn row(&self, id: EntityId) -> Result<Option<RuleRow>, Self::Error> {
        Ok(self.0.get(&id).cloned())
    }

    fn edges_in(&self, target: EntityId, edge: Edge<'_>) -> Result<Vec<EntityId>, Self::Error> {
        Ok(self
            .0
            .iter()
            .filter_map(|(&id, row)| {
                let found = match edge {
                    Edge::Parent => row.parent == Some(target),
                    Edge::Relation(name) => row
                        .relations
                        .get(name)
                        .is_some_and(|links| links.contains(&target)),
                };
                found.then_some(id)
            })
            .collect())
    }
}

fn board(tc: &TestCase, schema: &Schema) -> Board {
    let count = tc.draw(gs::integers::<u8>().min_value(1).max_value(9));
    let peer = || gs::integers::<u8>().min_value(1).max_value(count + 1);
    Board(
        (1..=count)
            .map(|number| {
                let (status, resolution) = tc.draw(gs::sampled_from(vec![
                    ("NOT STARTED", None),
                    ("NEEDS REVIEW", None),
                    ("COMPLETE", Some("DONE")),
                    ("COMPLETE", Some("WONTFIX")),
                ]));
                let parent = tc.draw(gs::integers::<u8>().max_value(count + 1));
                let relations = [schema.blocker_relation(), schema.dependency_relation()]
                    .into_iter()
                    .map(|relation| {
                        let peers = tc.draw(gs::vecs(peer()).max_size(4));
                        (relation.clone(), peers.into_iter().map(id).collect())
                    })
                    .collect();
                (
                    id(number),
                    RuleRow {
                        status: schema.stored_task_status(status).unwrap().clone(),
                        resolution: resolution
                            .and_then(|word| schema.stored_task_resolution(word).cloned()),
                        parent: (parent != 0).then(|| id(parent)),
                        relations,
                    },
                )
            })
            .collect(),
    )
}

fn normalized(violations: Vec<Violation>, selected: impl Fn(EntityId) -> bool) -> Vec<Violation> {
    let mut result: Vec<_> = violations
        .into_iter()
        .filter_map(|mut violation| {
            let relevant = match &mut violation {
                Violation::OpenSubtask { parent, subtask }
                | Violation::NestedSubtask { parent, subtask } => {
                    selected(*parent) || selected(*subtask)
                }
                Violation::OpenBlocker { task, blocker } => selected(*task) || selected(*blocker),
                Violation::Cycle { tasks, .. } => {
                    tasks.sort_unstable();
                    tasks.iter().copied().any(&selected)
                }
            };
            relevant.then_some(violation)
        })
        .collect();
    result.sort_unstable();
    result
}

#[hegel::test]
fn focused_reports_match_whole_board_diagnostics(tc: TestCase) {
    let schema = Schema::format_1();
    let board = board(&tc, &schema);
    let oracle = || oracle::whole_board(&schema, &board.0);
    for id in board.0.keys().copied() {
        assert_eq!(
            normalized(active(&schema, &board, [id]).unwrap(), |_| true),
            normalized(oracle(), |key| key == id)
        );
    }
    assert_eq!(
        normalized(
            active(&schema, &board, board.0.keys().copied()).unwrap(),
            |_| true
        ),
        normalized(oracle(), |_| true)
    );
}
