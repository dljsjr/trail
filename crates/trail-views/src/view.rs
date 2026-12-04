use std::collections::BTreeMap;

use trail_config::MinKeyLength;
use trail_id::EntityId;
use trail_jcs::Value;
use trail_keys::ProjectKey;
use trail_layout::Tips;
use trail_one_line::{OneLine, Title};
use trail_op::Timestamp;
use trail_payload::RelationType;
use trail_schema::{ProjectStatus, TaskKind, TaskPriority, TaskResolution, TaskStatus};

use crate::ConflictView;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub id: EntityId,
    pub name: Option<String>,
}

impl Label {
    /// `id` with the name that `names` has for it.
    pub fn of(id: EntityId, names: &BTreeMap<EntityId, String>) -> Self {
        Self {
            id,
            name: names.get(&id).cloned(),
        }
    }

    pub fn full(&self) -> String {
        self.name.clone().unwrap_or_else(|| self.id.to_string())
    }
}

/// A stored value of a field as it is shown.
#[derive(Debug, Clone, PartialEq)]
pub enum FieldValue {
    Identity(Label),
    Value(Value),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationView {
    pub relation: RelationType,
    pub peer: Label,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskView {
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
    pub legacy_key: Option<String>,
    pub body: String,
    pub relations: Vec<RelationView>,
    pub conflicts: Vec<ConflictView>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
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
    pub conflicts: Vec<ConflictView>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoreView {
    pub tasks: Vec<TaskView>,
    pub projects: Vec<ProjectView>,
    pub min_key_length: MinKeyLength,
    pub tips: Tips,
}
