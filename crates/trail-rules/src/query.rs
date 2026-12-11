use std::collections::{BTreeMap, BTreeSet};

use trail_id::EntityId;
use trail_payload::RelationType;
use trail_schema::{TaskResolution, TaskStatus};

/// The task state needed by rules, without its text or log.
#[derive(Clone)]
pub struct RuleRow {
    pub status: TaskStatus,
    pub resolution: Option<TaskResolution>,
    pub parent: Option<EntityId>,
    pub relations: BTreeMap<RelationType, BTreeSet<EntityId>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge<'a> {
    Parent,
    Relation(&'a RelationType),
}

pub trait Query {
    type Error;

    fn row(&self, id: EntityId) -> Result<Option<RuleRow>, Self::Error>;

    /// Sources of the requested edge, in ID order.
    fn edges_in(&self, target: EntityId, edge: Edge<'_>) -> Result<Vec<EntityId>, Self::Error>;
}
