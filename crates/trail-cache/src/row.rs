use std::collections::{BTreeMap, BTreeSet};

use trail_entity::{Entity, Identity, Project, Read, Task, TaskConflict};
use trail_id::EntityId;
use trail_keys::ProjectKey;
use trail_object_id::ObjectId;
use trail_one_line::{OneLine, Title};
use trail_op::{EntityType, Timestamp};
use trail_payload::RelationType;
use trail_schema::{ProjectStatus, Schema, TaskKind, TaskPriority, TaskResolution, TaskStatus};
use trail_store::{StagedLog, StoredLog};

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

struct StagedReferences<'a> {
    added: usize,
    contains: &'a mut dyn FnMut(EntityType, EntityId) -> bool,
}

impl Projected {
    pub fn row(&self) -> &Row {
        &self.row
    }

    pub fn body(&self) -> Option<&str> {
        self.body.as_deref()
    }

    /// Projects the finalized log, checking the references its new records add.
    pub fn read_staged(
        schema: &Schema,
        staged: StagedLog,
        mut contains: impl FnMut(EntityType, EntityId) -> bool,
    ) -> Result<Self, trail_entity::Error> {
        let (kind, added, log) = staged.into_parts();
        Self::read_log(
            schema,
            kind,
            log,
            Some(StagedReferences {
                added,
                contains: &mut contains,
            }),
        )
    }

    pub fn read(
        schema: &Schema,
        kind: EntityType,
        stored: StoredLog,
    ) -> Result<Self, trail_entity::Error> {
        Self::read_log(schema, kind, stored, None)
    }

    fn read_log(
        schema: &Schema,
        kind: EntityType,
        stored: StoredLog,
        references: Option<StagedReferences<'_>>,
    ) -> Result<Self, trail_entity::Error> {
        let log_tree = stored.object_id();
        let (id, records) = stored.into_parts();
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
                } = checked(trail_entity::project(schema, id, records)?, references)?;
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
                RowData::Identity(checked(
                    trail_entity::identity(schema, id, records)?,
                    references,
                )?),
                None,
            ),
            EntityType::Task => {
                let (task, body) = TaskRow::split(checked(
                    trail_entity::task(schema, id, records)?,
                    references,
                )?);
                (RowData::Task(Box::new(task)), Some(body))
            }
        };
        Ok(Self {
            row: Row { id, log_tree, data },
            body,
        })
    }
}

fn checked<E: Entity>(
    read: Read<E>,
    references: Option<StagedReferences<'_>>,
) -> Result<E, trail_entity::Error> {
    if let Some(StagedReferences { added, contains }) = references {
        read.log
            .check_written_references(added, contains)
            .map_err(|source| trail_entity::Error::Log {
                entity: read.log.log().entity(),
                source,
            })?;
    }
    Ok(read.entity)
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskRow {
    pub parent: EntityId,
    pub kind: TaskKind,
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
    pub fn into_task(self, id: EntityId, body: String) -> Task {
        Task {
            id,
            parent: self.parent,
            kind: self.kind,
            title: self.title,
            status: self.status,
            priority: self.priority,
            resolution: self.resolution,
            assignee: self.assignee,
            reporter: self.reporter,
            legacy_keys: self.legacy_keys,
            body,
            relations: self.relations,
            conflicts: self.conflicts,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }

    fn split(task: Task) -> (Self, String) {
        let Task {
            id: _,
            parent,
            kind,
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
                parent,
                kind,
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
