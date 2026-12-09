use std::collections::BTreeMap;

use trail_id::EntityId;
use trail_jcs::Value;
use trail_keys::{ProjectKey, TaskRef};
use trail_payload::{FieldName, RelationType};
use trail_schema::TaskKind;

use crate::BlockValues;

/// A task's Markdown as read from a draft. A part in conflict, or whose line
/// was removed, has no value here.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedFile {
    pub placement: Placement,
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

/// A project as a task file names it.
#[derive(Debug, Clone, PartialEq)]
pub enum ProjectReference {
    Id(EntityId),
    Key(ProjectKey),
}
