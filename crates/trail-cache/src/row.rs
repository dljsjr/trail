use std::collections::{BTreeMap, BTreeSet};

use trail_entity::{Placement, Task, TaskConflict};
use trail_id::EntityId;
use trail_object_id::ObjectId;
use trail_one_line::Title;
use trail_op::Timestamp;
use trail_payload::RelationType;
use trail_schema::{Schema, TaskPriority, TaskResolution, TaskStatus};
use trail_store::StoredLog;

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub log_tree: ObjectId,
    pub highest_lamport: u64,
    pub task: TaskRow,
}

#[derive(Debug)]
pub struct Projected {
    row: Row,
    body: String,
}

impl Projected {
    pub fn row(&self) -> &Row {
        &self.row
    }

    pub fn body(&self) -> &str {
        &self.body
    }

    pub fn read_task(schema: &Schema, stored: StoredLog) -> Result<Self, trail_entity::Error> {
        let log_tree = stored.object_id();
        let highest_lamport = stored.records.last().lamport();
        let checked = trail_entity::task(schema, stored.entity, stored.records)?;
        let (task, body) = TaskRow::split(checked.entity);
        Ok(Self {
            row: Row {
                log_tree,
                highest_lamport,
                task,
            },
            body,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskRow {
    pub id: EntityId,
    pub placement: Placement,
    pub title: Title,
    pub status: TaskStatus,
    pub priority: TaskPriority,
    pub resolution: Option<TaskResolution>,
    pub assignee: EntityId,
    pub reporter: EntityId,
    pub legacy_keys: Option<Vec<String>>,
    pub relations: BTreeMap<RelationType, BTreeSet<EntityId>>,
    pub conflicts: Vec<TaskConflict>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl TaskRow {
    fn split(task: Task) -> (Self, String) {
        let Task {
            id,
            placement,
            title,
            status,
            priority,
            resolution,
            assignee,
            reporter,
            legacy_keys,
            body,
            relations,
            conflicts,
            created_at,
            updated_at,
        } = task;
        (
            Self {
                id,
                placement,
                title,
                status,
                priority,
                resolution,
                assignee,
                reporter,
                legacy_keys,
                relations,
                conflicts,
                created_at,
                updated_at,
            },
            body,
        )
    }
}

#[cfg(test)]
mod tests;
