use std::collections::BTreeMap;

use trail_entity::Project;
use trail_id::EntityId;
use trail_jcs::Value;
use trail_keys::{ProjectKey, label_or_id};
use trail_one_line::{OneLine, Title};
use trail_op::Timestamp;
use trail_payload::RelationType;
use trail_schema::{ProjectStatus, TaskKind, TaskPriority, TaskResolution, TaskStatus};

use crate::{ConflictView, RuleConflict};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub id: EntityId,
    pub name: Option<String>,
}

impl Label {
    /// `id` with the name that `names` has for it.
    pub fn of(id: EntityId, names: &BTreeMap<EntityId, impl AsRef<str>>) -> Self {
        Self {
            id,
            name: names.get(&id).map(|name| name.as_ref().to_owned()),
        }
    }

    pub fn full(&self) -> String {
        label_or_id(self.id, self.name.clone())
    }
}

/// A stored value of a field as it is shown.
#[derive(Debug, Clone, PartialEq)]
pub enum FieldValue {
    Identity(Label),
    Value(Value),
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskSummary {
    pub id: EntityId,
    pub key: String,
    pub project: Label,
    pub kind: TaskKind,
    pub parent: Option<Label>,
    pub title: Title,
    pub status: TaskStatus,
    pub priority: TaskPriority,
    pub resolution: Option<TaskResolution>,
    pub assignee: Label,
    pub reporter: Label,
    pub body: String,
    /// The peers of each relation type that has any, in the order of their labels.
    pub relations: BTreeMap<RelationType, Vec<Label>>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskListRow {
    pub key: String,
    pub kind: TaskKind,
    pub status: TaskStatus,
    pub priority: TaskPriority,
    pub title: Title,
}

impl From<TaskSummary> for TaskListRow {
    fn from(task: TaskSummary) -> Self {
        Self {
            key: task.key,
            kind: task.kind,
            status: task.status,
            priority: task.priority,
            title: task.title,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskView {
    pub summary: TaskSummary,
    pub legacy_keys: Option<Vec<String>>,
    pub conflicts: Vec<ConflictView>,
    pub rule_conflicts: Vec<RuleConflict>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectView {
    pub id: EntityId,
    pub key: ProjectKey,
    pub name: OneLine,
    pub description: Option<OneLine>,
    pub when_to_read: Option<OneLine>,
    pub status: Option<ProjectStatus>,
    pub body: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl ProjectView {
    pub fn from_row(id: EntityId, project: &trail_cache::ProjectRow, body: String) -> Self {
        Self {
            id,
            key: project.key.clone(),
            name: project.name.clone(),
            description: project.description.clone(),
            when_to_read: project.when_to_read.clone(),
            status: project.status.clone(),
            body,
            created_at: project.created_at,
            updated_at: project.updated_at,
        }
    }
}

impl From<&Project> for ProjectView {
    fn from(project: &Project) -> Self {
        Self {
            id: project.id,
            key: project.key.clone(),
            name: project.name.clone(),
            description: project.description.clone(),
            when_to_read: project.when_to_read.clone(),
            status: project.status.clone(),
            body: project.body.clone(),
            created_at: project.created_at,
            updated_at: project.updated_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectListRow {
    pub key: ProjectKey,
    pub name: OneLine,
    pub description: Option<OneLine>,
}

impl From<trail_cache::ProjectRow> for ProjectListRow {
    fn from(project: trail_cache::ProjectRow) -> Self {
        Self {
            key: project.key,
            name: project.name,
            description: project.description,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoreView {
    pub tasks: Vec<TaskView>,
    pub projects: Vec<ProjectView>,
}
