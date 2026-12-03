use std::collections::BTreeMap;

use trail_config::MinKeyLength;
use trail_id::EntityId;
use trail_jcs::Value;
use trail_keys::ProjectKey;
use trail_payload::{FieldName, RelationType};

use crate::ConflictView;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub id: EntityId,
    pub name: Option<String>,
}

impl Label {
    pub fn full(&self) -> String {
        self.name.clone().unwrap_or_else(|| self.id.to_string())
    }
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
    pub project: Option<Label>,
    pub kind: Option<String>,
    pub parent: Option<Label>,
    pub assignee: Option<Label>,
    pub reporter: Option<Label>,
    pub fields: BTreeMap<FieldName, Value>,
    pub body: String,
    pub relations: Vec<RelationView>,
    pub conflicts: Vec<ConflictView>,
    pub created_at: Option<u64>,
    pub updated_at: Option<u64>,
    pub holds_newer_data: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectView {
    pub id: EntityId,
    pub key: Option<ProjectKey>,
    pub fields: BTreeMap<FieldName, Value>,
    pub body: String,
    pub conflicts: Vec<ConflictView>,
    pub created_at: Option<u64>,
    pub updated_at: Option<u64>,
    pub holds_newer_data: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct StoreTips {
    pub identities: Option<String>,
    pub tasks: Option<String>,
    pub projects: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoreView {
    pub tasks: Vec<TaskView>,
    pub projects: Vec<ProjectView>,
    pub min_key_length: MinKeyLength,
    pub tips: StoreTips,
}
