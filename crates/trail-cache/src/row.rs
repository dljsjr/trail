use std::collections::{BTreeMap, BTreeSet};

use trail_entity::{Placement, Task, TaskConflict};
use trail_id::EntityId;
use trail_object_id::ObjectId;
use trail_one_line::Title;
use trail_op::Timestamp;
use trail_payload::RelationType;
use trail_schema::{TaskData, TaskPriority, TaskResolution, TaskStatus, TypedLog};

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub log_tree: ObjectId,
    pub highest_lamport: u64,
    pub task: TaskRow,
}

#[derive(Debug)]
pub struct Projected {
    pub row: Row,
    pub body: String,
}

impl Projected {
    pub fn task(log_tree: ObjectId, checked: TypedLog<'_, TaskData>) -> Self {
        let highest_lamport = checked
            .log()
            .entries()
            .last()
            .map_or(0, |entry| entry.record().lamport());
        let (task, body) = TaskRow::split(Task::from_log(checked));
        Self {
            row: Row {
                log_tree,
                highest_lamport,
                task,
            },
            body,
        }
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
    pub fn split(task: Task) -> (Self, String) {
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
