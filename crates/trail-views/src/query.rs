use std::convert::Infallible;

use trail_id::EntityId;
use trail_rules::{Edge, Query, RuleRow};

use crate::State;

impl Query for State {
    type Error = Infallible;

    fn row(&self, id: EntityId) -> Result<Option<RuleRow>, Self::Error> {
        Ok(self.task(id).map(|read| {
            let task = &read.entity;
            RuleRow {
                status: task.status.clone(),
                resolution: task.resolution.clone(),
                parent: task.placement.parent,
                relations: task.relations.clone(),
            }
        }))
    }

    fn edges_in(&self, target: EntityId, edge: Edge<'_>) -> Result<Vec<EntityId>, Self::Error> {
        Ok(self
            .tasks()
            .filter_map(|task| {
                let matches = match edge {
                    Edge::Parent => task.placement.parent == Some(target),
                    Edge::Relation(name) => task
                        .relations
                        .get(name)
                        .is_some_and(|peers| peers.contains(&target)),
                };
                matches.then_some(task.id)
            })
            .collect())
    }
}
