use std::collections::{BTreeMap, BTreeSet};

use trail_entity::{Identity, Placement, Project, Task, TaskConflict};
use trail_id::EntityId;
use trail_keys::ProjectKey;
use trail_object_id::ObjectId;
use trail_one_line::{OneLine, Title};
use trail_op::{EntityType, Timestamp};
use trail_payload::RelationType;
use trail_schema::{ProjectStatus, Schema, TaskPriority, TaskResolution, TaskStatus};
use trail_store::StoredLog;

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: EntityId,
    pub log_tree: ObjectId,
    pub data: RowData,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RowData {
    Task(Box<TaskRow>),
    Project(ProjectRow),
    Identity(Identity),
}

impl Row {
    pub(crate) fn kind(&self) -> EntityType {
        match self.data {
            RowData::Task(_) => EntityType::Task,
            RowData::Project(_) => EntityType::Project,
            RowData::Identity(_) => EntityType::Identity,
        }
    }
}

#[derive(Debug)]
pub struct Projected {
    row: Row,
    body: Option<String>,
}

impl Projected {
    pub(crate) fn row(&self) -> &Row {
        &self.row
    }

    pub(crate) fn body(&self) -> Option<&str> {
        self.body.as_deref()
    }

    pub fn read(
        schema: &Schema,
        kind: EntityType,
        stored: StoredLog,
    ) -> Result<Self, trail_entity::Error> {
        let log_tree = stored.object_id();
        let id = stored.entity;
        let records = stored.records;
        let (data, body) = match kind {
            EntityType::Project => {
                let Project {
                    id: _,
                    key,
                    name,
                    description,
                    when_to_read,
                    status,
                    body,
                    created_at,
                    updated_at,
                } = trail_entity::project(schema, id, records)?.entity;
                let project = ProjectRow {
                    key,
                    name,
                    description,
                    when_to_read,
                    status,
                    created_at,
                    updated_at,
                };
                (RowData::Project(project), Some(body))
            }
            EntityType::Identity => (
                RowData::Identity(trail_entity::identity(schema, id, records)?.entity),
                None,
            ),
            EntityType::Task => {
                let (task, body) = TaskRow::split(trail_entity::task(schema, id, records)?.entity);
                (RowData::Task(Box::new(task)), Some(body))
            }
        };
        Ok(Self {
            row: Row { id, log_tree, data },
            body,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskRow {
    pub placement: Placement,
    pub title: Title,
    pub status: TaskStatus,
    pub priority: TaskPriority,
    pub resolution: Option<TaskResolution>,
    pub assignee: EntityId,
    pub reporter: EntityId,
    pub legacy_keys: Option<Vec<String>>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub relations: BTreeMap<RelationType, BTreeSet<EntityId>>,
    pub conflicts: Vec<TaskConflict>,
}

impl TaskRow {
    fn split(task: Task) -> (Self, String) {
        let Task {
            id: _,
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
                placement,
                title,
                status,
                priority,
                resolution,
                assignee,
                reporter,
                legacy_keys,
                created_at,
                updated_at,
                relations,
                conflicts,
            },
            body,
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectRow {
    pub key: ProjectKey,
    pub name: OneLine,
    pub description: Option<OneLine>,
    pub when_to_read: Option<OneLine>,
    pub status: Option<ProjectStatus>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[cfg(test)]
mod tests;
