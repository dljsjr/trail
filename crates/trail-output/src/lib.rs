//! Text and JSON formatters for command results. Each method returns the
//! complete output without a final line feed.

use std::{collections::BTreeMap, path::Path, str::FromStr};

use trail_board::{ProjectView, TaskView};
use trail_jcs::Value;
use trail_payload::FieldName;

mod json;
mod text;
mod time;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Format {
    #[default]
    Text,
    Json,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("unknown output format {0:?}. Use one of: text, json")]
pub struct UnknownFormat(String);

impl FromStr for Format {
    type Err = UnknownFormat;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        match input.to_ascii_lowercase().as_str() {
            "text" => Ok(Self::Text),
            "json" => Ok(Self::Json),
            _ => Err(UnknownFormat(input.to_owned())),
        }
    }
}

impl Format {
    pub fn initialized(self, repository: &Path) -> String {
        match self {
            Self::Text => format!("Initialized Trail in {}", repository.display()),
            Self::Json => json::initialized(repository).to_string(),
        }
    }

    pub fn task(self, task: &TaskView) -> String {
        match self {
            Self::Text => text::task(task),
            Self::Json => json::task(task).to_string(),
        }
    }

    pub fn tasks(self, tasks: &[TaskView]) -> String {
        match self {
            Self::Text => text::tasks(tasks),
            Self::Json => json::array(tasks.iter().map(json::task)),
        }
    }

    pub fn project(self, project: &ProjectView) -> String {
        match self {
            Self::Text => text::project(project),
            Self::Json => json::project(project).to_string(),
        }
    }

    pub fn projects(self, projects: &[ProjectView]) -> String {
        match self {
            Self::Text => text::projects(projects),
            Self::Json => json::array(projects.iter().map(json::project)),
        }
    }
}

fn field<'a>(fields: &'a BTreeMap<FieldName, Value>, name: &str) -> Option<&'a Value> {
    fields.get(&name.parse().expect("known field names are valid"))
}
