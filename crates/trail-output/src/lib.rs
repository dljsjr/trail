//! Text and JSON formatters for command results. Each method returns the
//! complete output without a final line feed.

use std::{collections::BTreeMap, path::Path, str::FromStr};

use serde::Serialize;
use trail_commands::{Change, ProjectView, SyncReport, TaskView};
use trail_jcs::Value;
use trail_payload::FieldName;
use trail_schema::{RelationType, Schema};

mod json;
mod text;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Format {
    #[default]
    Text,
    Json,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("must be 'text' or 'json'")]
pub struct UnknownFormat;

impl FromStr for Format {
    type Err = UnknownFormat;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        match input.to_ascii_lowercase().as_str() {
            "text" => Ok(Self::Text),
            "json" => Ok(Self::Json),
            _ => Err(UnknownFormat),
        }
    }
}

/// The JSON form of a result couldn't be written, which only a bug causes.
#[derive(Debug, thiserror::Error)]
#[error("Couldn't write the result as JSON")]
pub struct JsonError(#[from] serde_json::Error);

impl Format {
    pub fn initialized(self, repository: &Path) -> Result<String, JsonError> {
        Ok(match self {
            Self::Text => format!("Initialized Trail in {}", repository.display()),
            Self::Json => write(&json::initialized(repository))?,
        })
    }

    pub fn synced(self, report: &SyncReport) -> Result<String, JsonError> {
        Ok(match self {
            Self::Text => text::synced(report),
            Self::Json => write(&json::synced(report))?,
        })
    }

    pub fn task(self, task: &TaskView, schema: &Schema) -> Result<String, JsonError> {
        Ok(match self {
            Self::Text => text::task(task, schema),
            Self::Json => write(&json::task(task, schema))?,
        })
    }

    pub fn task_show(self, task: &TaskView, schema: &Schema) -> Result<String, JsonError> {
        Ok(match self {
            Self::Text => text::task_show(task, schema),
            Self::Json => write(&json::task_show(task, schema))?,
        })
    }

    pub fn tasks(self, tasks: &[TaskView], schema: &Schema) -> Result<String, JsonError> {
        Ok(match self {
            Self::Text => text::tasks(tasks),
            Self::Json => write(
                &tasks
                    .iter()
                    .map(|task| json::task(task, schema))
                    .collect::<Vec<_>>(),
            )?,
        })
    }

    pub fn history(self, changes: &[Change]) -> Result<String, JsonError> {
        Ok(match self {
            Self::Text => text::history(changes),
            Self::Json => write(&changes.iter().map(json::change).collect::<Vec<_>>())?,
        })
    }

    pub fn project(self, project: &ProjectView) -> Result<String, JsonError> {
        Ok(match self {
            Self::Text => text::project(project),
            Self::Json => write(&json::project(project))?,
        })
    }

    pub fn projects(self, projects: &[ProjectView]) -> Result<String, JsonError> {
        Ok(match self {
            Self::Text => text::projects(projects),
            Self::Json => write(&projects.iter().map(json::project).collect::<Vec<_>>())?,
        })
    }
}

fn write(shape: &impl Serialize) -> Result<String, JsonError> {
    Ok(serde_json::to_string(shape)?)
}

/// The keys of a task's peers, sorted, for each relation type of the schema.
fn relations(task: &TaskView, schema: &Schema) -> Vec<(RelationType, Vec<String>)> {
    schema
        .relation_types()
        .iter()
        .map(|relation| {
            let mut peers: Vec<_> = task
                .relations
                .iter()
                .filter(|link| link.relation.as_str() == relation.as_str())
                .map(|link| link.peer.full())
                .collect();
            peers.sort();
            (relation.clone(), peers)
        })
        .collect()
}

fn field<'a>(fields: &'a BTreeMap<FieldName, Value>, name: &str) -> Option<&'a Value> {
    fields.get(&name.parse().expect("known field names are valid"))
}
