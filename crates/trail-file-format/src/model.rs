use std::{collections::BTreeMap, fmt};

use trail_id::EntityId;
use trail_jcs::Value;
use trail_keys::{ProjectKey, TaskRef};
use trail_op::EntityType;
use trail_payload::{FieldName, RelationType};
use trail_schema::{TaskKind, fields};

use crate::ParsedBlock;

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
    pub(crate) fn of(key: &'a str, ty: EntityType) -> Self {
        let task = ty == EntityType::Task;
        match (task, key) {
            (true, key) if key == fields::TITLE.as_str() => Self::Title,
            (true, "project") => Self::Project,
            (true, "kind") => Self::Kind,
            (true, "parent") => Self::Parent,
            (_, "created_at") => Self::Created,
            (_, "updated_at") => Self::Updated,
            _ => Self::Field(key),
        }
    }
}

/// A task or project file as read from the working tree. A part that is in
/// conflict, or whose line was removed, has no value here.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedFile {
    pub kind: ParsedKind,
    /// The fields with their values as read, none of which is null. The
    /// schema judges them.
    pub fields: BTreeMap<FieldName, Value>,
    /// Trail writes the two times; a reader only compares them.
    pub created_at: Option<Value>,
    pub updated_at: Option<Value>,
    pub body: String,
    pub blocks: Vec<ParsedBlock>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ParsedKind {
    Task {
        placement: Placement,
        relations: BTreeMap<RelationType, Vec<TaskReference>>,
    },
    Project,
}

/// Where a task file says its task is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Placement {
    pub project: Option<ProjectReference>,
    pub kind: Option<TaskKind>,
    pub parent: Option<TaskReference>,
}

/// A task as a file names it: by its ID, or by a key that a reader resolves
/// (spec 13.4).
#[derive(Debug, Clone, PartialEq)]
pub enum TaskReference {
    Id(EntityId),
    Key(TaskRef),
}

impl fmt::Display for TaskReference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Id(id) => id.fmt(f),
            Self::Key(key) => key.fmt(f),
        }
    }
}

/// A project as a task file names it (spec 13.3).
#[derive(Debug, Clone, PartialEq)]
pub enum ProjectReference {
    Id(EntityId),
    Key(ProjectKey),
}
