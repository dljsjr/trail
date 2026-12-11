use std::collections::BTreeMap;

use trail_id::EntityId;
use trail_jcs::Value;
use trail_keys::{ProjectKey, TaskRef};
use trail_payload::{FieldName, RelationType};
use trail_schema::TaskKind;

use crate::{BlockValues, ValueError};

/// A task's Markdown as read from a draft. A part in conflict, or whose line
/// was removed, has no value here.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedFile {
    pub placement: Placement,
    pub parent_block: Option<BlockValues<ParentReference>>,
    pub relations: BTreeMap<RelationType, Vec<TaskRef>>,
    pub fields: BTreeMap<FieldName, FieldLine<Value>>,
    /// Trail writes the two times; a reader only compares them.
    pub created_at: Option<Value>,
    pub updated_at: Option<Value>,
    pub body: Body,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FieldLine<T> {
    Plain(T),
    Block(BlockValues<Option<T>>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Body {
    Plain(String),
    Block(BlockValues<String>),
}

/// Where a task file says its task is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Placement {
    pub project: Option<ProjectReference>,
    pub kind: Option<TaskKind>,
    pub parent: Option<TaskRef>,
}

/// One value in a parent conflict block.
#[derive(Debug, Clone, PartialEq)]
pub enum ParentReference {
    Project(ProjectReference),
    Task(TaskRef),
}

/// The spelling of a project key or ID in a draft.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectReference(String);

impl ProjectReference {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ProjectReference {
    type Error = ValueError;

    fn try_from(reference: String) -> Result<Self, ValueError> {
        if reference.parse::<ProjectKey>().is_ok() || reference.parse::<EntityId>().is_ok() {
            Ok(Self(reference))
        } else {
            Err(ValueError::ProjectReference(reference))
        }
    }
}
