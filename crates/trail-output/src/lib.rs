//! Text and JSON formatters for command results. Each method returns the
//! complete output without a final line feed.

use std::{collections::BTreeMap, path::Path, str::FromStr};

use trail_board::{Change, ProjectView, SyncReport, TargetPart, TaskView};
use trail_jcs::Value;
use trail_payload::FieldName;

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

impl Format {
    pub fn initialized(self, repository: &Path) -> String {
        match self {
            Self::Text => format!("Initialized Trail in {}", repository.display()),
            Self::Json => json::initialized(repository).to_string(),
        }
    }

    pub fn synced(self, report: &SyncReport) -> String {
        match self {
            Self::Text if report.joined => {
                format!("Joined the Trail data on Git remote `{}`.", report.remote)
            }
            Self::Text if report.integrated == 0 && report.pushed == 0 => {
                format!(
                    "Trail data is up to date with Git remote `{}`.",
                    report.remote
                )
            }
            Self::Text => format!("Synced Trail data with Git remote `{}`.", report.remote),
            Self::Json => serde_json::json!({
                "remote": report.remote.as_str(),
                "joined": report.joined,
                "integrated": report.integrated,
                "pushed": report.pushed,
            })
            .to_string(),
        }
    }

    pub fn task(self, task: &TaskView) -> String {
        match self {
            Self::Text => text::task(task),
            Self::Json => json::task(task).to_string(),
        }
    }

    pub fn task_show(self, task: &TaskView) -> String {
        match self {
            Self::Text => text::task_show(task),
            Self::Json => json::task_show(task).to_string(),
        }
    }

    pub fn tasks(self, tasks: &[TaskView]) -> String {
        match self {
            Self::Text => text::tasks(tasks),
            Self::Json => json::array(tasks.iter().map(json::task)),
        }
    }

    pub fn history(self, changes: &[Change]) -> String {
        match self {
            Self::Text => text::history(changes),
            Self::Json => json::array(changes.iter().map(json::change)),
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

/// What a conflict target is called: the member that `task show` names it by.
fn part_name(part: &TargetPart) -> &str {
    match part {
        TargetPart::Field(name) => name.as_str(),
        TargetPart::Body => "body",
        TargetPart::Placement => "placement",
        TargetPart::Relation { relation, .. } => relation.as_str(),
    }
}
