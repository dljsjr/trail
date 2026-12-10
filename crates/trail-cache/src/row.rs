use std::collections::{BTreeMap, BTreeSet};

use trail_entity::{CheckedField, Identity, Placement, Project, Task, TaskConflict};
use trail_id::EntityId;
use trail_keys::ProjectKey;
use trail_log::{ConflictValues, Log, OpenConflict, Values};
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
    pub highest_lamport: u64,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub data: RowData,
    pub relations: BTreeMap<RelationType, BTreeSet<EntityId>>,
    pub conflicts: Vec<TaskConflict>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RowData {
    Task(Box<TaskRow>),
    Project(ProjectRow),
    Identity(Identity),
}

impl Row {
    pub fn kind(&self) -> EntityType {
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
    pub fn row(&self) -> &Row {
        &self.row
    }

    pub fn body(&self) -> Option<&str> {
        self.body.as_deref()
    }

    pub fn read(
        schema: &Schema,
        kind: EntityType,
        stored: StoredLog,
    ) -> Result<Self, trail_entity::Error> {
        let log_tree = stored.object_id();
        let highest_lamport = stored.records.last().lamport();
        let entity = stored.entity;
        let records = stored.records;
        Ok(match kind {
            EntityType::Project => {
                let checked = trail_entity::project(schema, entity, records)?;
                let Project {
                    key,
                    name,
                    description,
                    when_to_read,
                    status,
                    body,
                    ..
                } = checked.entity;
                let data = RowData::Project(ProjectRow {
                    key,
                    name,
                    description,
                    when_to_read,
                    status,
                });
                Self::other(
                    log_tree,
                    highest_lamport,
                    checked.log.log(),
                    data,
                    Some(body),
                )
            }
            EntityType::Identity => {
                let checked = trail_entity::identity(schema, entity, records)?;
                Self::other(
                    log_tree,
                    highest_lamport,
                    checked.log.log(),
                    RowData::Identity(checked.entity),
                    None,
                )
            }
            EntityType::Task => {
                let checked = trail_entity::task(schema, entity, records)?;
                Self::task(log_tree, highest_lamport, checked.entity)
            }
        })
    }

    fn other(
        log_tree: ObjectId,
        highest_lamport: u64,
        log: &Log,
        data: RowData,
        body: Option<String>,
    ) -> Self {
        let mut relations = BTreeMap::<_, BTreeSet<_>>::new();
        for relation in log.relations() {
            relations
                .entry(relation.relation)
                .or_default()
                .insert(relation.peer);
        }
        let conflicts = log
            .open_conflicts()
            .map(|open| {
                let values = match &open.display.values {
                    ConflictValues::Field { name, values } => {
                        let typed = |value: &Option<_>| value.clone().map(CheckedField::Value);
                        ConflictValues::Field {
                            name: name.clone(),
                            values: Values {
                                base: typed(&values.base),
                                sides: values.sides.map_ref(|_, value| typed(value)),
                            },
                        }
                    }
                    ConflictValues::Body(values) => ConflictValues::Body(values.clone()),
                };
                OpenConflict {
                    id: open.display.id,
                    base_rank: open.display.base_rank,
                    values,
                }
            })
            .collect();
        Self {
            row: Row {
                id: log.entity(),
                log_tree,
                highest_lamport,
                created_at: log.created_at(),
                updated_at: log.updated_at(),
                data,
                relations,
                conflicts,
            },
            body,
        }
    }

    fn task(log_tree: ObjectId, highest_lamport: u64, task: Task) -> Self {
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
        let data = RowData::Task(Box::new(TaskRow {
            placement,
            title,
            status,
            priority,
            resolution,
            assignee,
            reporter,
            legacy_keys,
        }));
        Self {
            row: Row {
                id,
                log_tree,
                highest_lamport,
                created_at,
                updated_at,
                data,
                relations,
                conflicts,
            },
            body: Some(body),
        }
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
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectRow {
    pub key: ProjectKey,
    pub name: OneLine,
    pub description: Option<OneLine>,
    pub when_to_read: Option<OneLine>,
    pub status: Option<ProjectStatus>,
}

#[cfg(test)]
mod tests;
