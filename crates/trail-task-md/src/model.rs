use std::collections::BTreeMap;

use trail_jcs::Value;
use trail_keys::{ProjectRef, TaskRef};
use trail_payload::{FieldName, RelationType};
use trail_schema::TaskKind;

use crate::{BlockValues, ValueError};

/// A task's Markdown as read from a draft. A part in conflict, or whose line
/// was removed, has no value here.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedFile {
    pub location: ParsedLocation,
    pub kind: Option<TaskKind>,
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
#[derive(Debug, Clone, PartialEq)]
pub enum ParsedLocation {
    Lines {
        project: Option<ProjectReference>,
        parent: Option<TaskRef>,
    },
    Block(BlockValues<ParentReference>),
}

/// One value in a parent conflict block.
#[derive(Debug, Clone, PartialEq)]
pub enum ParentReference {
    Project(ProjectReference),
    Task(TaskRef),
}

/// The spelling of a project key or ID in a draft.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectReference {
    spelling: String,
    reference: ProjectRef,
}

impl ProjectReference {
    pub fn as_str(&self) -> &str {
        &self.spelling
    }

    pub fn reference(&self) -> &ProjectRef {
        &self.reference
    }
}

impl TryFrom<String> for ProjectReference {
    type Error = ValueError;

    fn try_from(spelling: String) -> Result<Self, ValueError> {
        match spelling.parse() {
            Ok(reference) => Ok(Self {
                spelling,
                reference,
            }),
            Err(_) => Err(ValueError::ProjectReference(spelling)),
        }
    }
}
