//! Text and JSON formatters for command results. Each method returns the
//! complete output without a final line feed.

use std::{path::Path, str::FromStr};

use serde::Serialize;
use trail_commands::{ImportMode, ImportReport, SyncReport};
use trail_history::Change;
use trail_payload::RelationType;
use trail_schema::Schema;
use trail_views::{Label, ProjectListRow, ProjectView, TaskSummary, TaskView};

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

    pub fn imported(self, report: &ImportReport, mode: ImportMode) -> Result<String, JsonError> {
        let action = match mode {
            ImportMode::Preview => "Would import",
            ImportMode::Publish => "Imported",
        };
        Ok(match self {
            Self::Text => format!(
                "{action} from {}: {}\nProjects: {}. Tasks: {} (including {} archived). Identities: {}. Moved keys: {}.\nParent links: {}. Relations: {} `blocked_by`, {} `depends_on`, {} `related`.",
                report.commit,
                report.path,
                report.projects,
                report.tasks,
                report.archived_tasks,
                report.identities,
                report.moved_keys,
                report.parent_links,
                report.relations.blocked_by,
                report.relations.depends_on,
                report.relations.related,
            ),
            Self::Json => write(&serde_json::json!({
                "source": {"commit": report.commit.to_string(), "path": report.path},
                "counts": {
                    "projects": report.projects, "tasks": report.tasks, "identities": report.identities,
                    "archived_tasks": report.archived_tasks, "moved_keys": report.moved_keys,
                    "parent_links": report.parent_links,
                    "relations": {
                        "blocked_by": report.relations.blocked_by,
                        "depends_on": report.relations.depends_on,
                        "related": report.relations.related,
                    },
                },
                "dry_run": matches!(mode, ImportMode::Preview),
            }))?,
        })
    }

    pub fn task(self, task: &TaskSummary, schema: &Schema) -> Result<String, JsonError> {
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

    pub fn tasks(self, tasks: &[TaskSummary], schema: &Schema) -> Result<String, JsonError> {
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
            Self::Text => project_rows(
                &projects
                    .iter()
                    .map(ProjectListRow::from)
                    .collect::<Vec<_>>(),
            ),
            Self::Json => write(&projects.iter().map(json::project).collect::<Vec<_>>())?,
        })
    }
}

pub fn project_rows(projects: &[ProjectListRow]) -> String {
    text::projects(projects)
}

fn write(shape: &impl Serialize) -> Result<String, JsonError> {
    Ok(serde_json::to_string(shape)?)
}

/// The keys of a task's peers for each relation type of the schema.
fn relations(task: &TaskSummary, schema: &Schema) -> Vec<(RelationType, Vec<String>)> {
    schema
        .relation_types()
        .iter()
        .map(|relation| {
            let peers = task.relations.get(relation).into_iter().flatten();
            (relation.clone(), peers.map(Label::full).collect())
        })
        .collect()
}
