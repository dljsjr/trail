//! Workflow facts about typed tasks, independent of who changed them.

use trail_id::EntityId;
use trail_payload::RelationType;
use trail_schema::{Schema, TaskStatus};

mod active;
mod cycle;
mod graph;
mod proposed;
mod query;

pub use active::active;
pub use proposed::{Destination, Refusal, introduced, plan_move};
pub use query::{Edge, Query, RuleRow};

#[cfg(test)]
mod test_task;

#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(PartialOrd, Ord))]
pub enum Violation {
    OpenSubtask {
        parent: EntityId,
        subtask: EntityId,
    },
    OpenBlocker {
        task: EntityId,
        blocker: EntityId,
    },
    Cycle {
        relation: RelationType,
        tasks: Vec<EntityId>,
    },
    NestedSubtask {
        parent: EntityId,
        subtask: EntityId,
    },
}

fn open_subtask(schema: &Schema, parent: &TaskStatus, child: &TaskStatus) -> bool {
    schema.is_closed(parent) && !schema.is_closed(child)
}

fn acyclic_relations(schema: &Schema) -> [&RelationType; 2] {
    [schema.blocker_relation(), schema.dependency_relation()]
}
