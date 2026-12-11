use std::collections::{BTreeMap, BTreeSet};

use trail_cache::{Projected, RowData, TaskRow};
use trail_entity::Task;
use trail_id::EntityId;
use trail_identity_labels::IdentityNames;
use trail_rules::{Edge, Query, RuleRow};

use super::{PinnedBoard, parents::Parents};
use crate::{Error, TaskSummary};

/// The task rows that the writer is about to publish together.
pub struct StagedBoard<'board, 'store> {
    before: &'board PinnedBoard<'store>,
    tasks: BTreeMap<EntityId, &'board TaskRow>,
    parents: Parents,
}

impl<'store> PinnedBoard<'store> {
    pub fn with_staged_tasks<'board>(
        &'board self,
        staged: &'board [Projected],
    ) -> StagedBoard<'board, 'store> {
        let tasks: BTreeMap<_, _> = staged
            .iter()
            .filter_map(|projected| {
                let row = projected.row();
                match &row.data {
                    RowData::Task(task) => Some((row.id, task.as_ref())),
                    _ => None,
                }
            })
            .collect();
        let parents = tasks.iter().map(|(&id, row)| (id, row.parent)).collect();
        StagedBoard {
            before: self,
            tasks,
            parents,
        }
    }
}

impl StagedBoard<'_, '_> {
    pub fn task_summary(
        &self,
        task: &Task,
        author: Option<(EntityId, IdentityNames<'_>)>,
    ) -> Result<TaskSummary, Error> {
        self.before.staged_summary(task, author, &self.parents)
    }

    pub fn task_key(&self, task: &Task) -> Result<Option<String>, Error> {
        let project = self.before.location(task.parent, &self.parents)?.project();
        self.before
            .key_including(task.id, project, &self.parents, Some(task))
    }
}

impl Query for StagedBoard<'_, '_> {
    type Error = Error;

    fn row(&self, id: EntityId) -> Result<Option<RuleRow>, Error> {
        match self.tasks.get(&id) {
            Some(&task) => Ok(Some(self.before.rule_row(task))),
            None => self.before.row(id),
        }
    }

    fn edges_in(&self, target: EntityId, edge: Edge<'_>) -> Result<Vec<EntityId>, Error> {
        let still_present = self
            .before
            .edges_in(target, edge)?
            .into_iter()
            .filter(|id| !self.tasks.contains_key(id));
        let staged = self.tasks.iter().filter_map(|(&id, row)| {
            let matches = match edge {
                Edge::Parent => row.parent == target,
                Edge::Relation(relation) => row
                    .relations
                    .get(relation)
                    .is_some_and(|peers| peers.contains(&target)),
            };
            matches.then_some(id)
        });
        let sources: BTreeSet<_> = still_present.chain(staged).collect();
        Ok(sources.into_iter().collect())
    }
}
