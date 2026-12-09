use std::collections::BTreeMap;

use trail_id::EntityId;
use trail_jcs::Value;
use trail_keys::{ProjectKey, TaskRef};
use trail_payload::{FieldName, RelationType};
use trail_schema::{TaskKind, fields};

use crate::BlockValues;

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Slot<'a> {
    Title,
    Project,
    Kind,
    Parent,
    Field(&'a str),
    Created,
    Updated,
    Relation(&'a str),
}

impl<'a> Slot<'a> {
    /// The place of a key that isn't a relation type.
    pub(crate) fn of(key: &'a str) -> Self {
        match key {
            key if key == fields::TITLE.as_str() => Self::Title,
            "project" => Self::Project,
            "kind" => Self::Kind,
            "parent" => Self::Parent,
            "created_at" => Self::Created,
            "updated_at" => Self::Updated,
            _ => Self::Field(key),
        }
    }
}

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
