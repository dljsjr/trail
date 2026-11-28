use std::{path::PathBuf, str::FromStr, sync::LazyLock};

use clap::{Parser, Subcommand};
use trail_id::EntityId;
use trail_keys::{ProjectKey, TaskRef};
use trail_output::Format;
use trail_task::{Body, Title};
use trail_text::OneLine;
use trail_vocab::{TaskKind, TaskPriority, TaskResolution, TaskStatus, UnknownValue, Vocabulary};

#[derive(Debug, Parser)]
#[command(
    name = "trail",
    version,
    about = "A task tracker that keeps its tasks in Git"
)]
pub struct Cli {
    /// Run as if started in this directory
    #[arg(
        short = 'C',
        long = "directory",
        global = true,
        value_name = "DIR",
        default_value = "."
    )]
    pub directory: PathBuf,
    /// Output format: text or json
    #[arg(short, long, global = true, default_value = "text")]
    pub format: Format,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Create the store in this repository
    Init,
    /// Create, list, and show projects
    #[command(subcommand)]
    Project(ProjectCommand),
    /// Create, show, list, and change tasks
    #[command(subcommand)]
    Task(TaskCommand),
}

#[derive(Debug, Subcommand)]
pub enum ProjectCommand {
    /// Create a project
    Create {
        key: ProjectKey,
        #[arg(long)]
        name: OneLine,
        #[arg(long)]
        description: Option<OneLine>,
        #[arg(long)]
        when_to_read: Option<OneLine>,
    },
    /// List the projects
    List,
    /// Show one project
    Show { key: ProjectKey },
}

#[derive(Debug, Subcommand)]
pub enum TaskCommand {
    /// Create a task, bug, or subtask
    Create {
        #[arg(short, long)]
        project: ProjectKey,
        #[arg(short, long)]
        title: Title,
        /// TASK, BUG, or SUBTASK. Defaults to SUBTASK with --parent, otherwise TASK
        #[arg(short, long, value_parser = kind)]
        kind: Option<TaskKind>,
        #[arg(long)]
        parent: Option<TaskRef>,
        /// LOW, MEDIUM, or HIGH. Defaults to MEDIUM
        #[arg(long, value_parser = priority)]
        priority: Option<TaskPriority>,
        #[arg(long = "desc")]
        description: Option<Body>,
    },
    /// Show one task
    Show { task: TaskRef },
    /// List tasks, oldest first
    List {
        #[arg(short, long)]
        project: Option<ProjectKey>,
        #[arg(short, long, value_parser = status)]
        status: Option<TaskStatus>,
        #[arg(long)]
        parent: Option<TaskRef>,
    },
    /// Change fields of a task
    Update {
        task: TaskRef,
        #[arg(short, long)]
        title: Option<Title>,
        #[arg(short, long, value_parser = status)]
        status: Option<TaskStatus>,
        #[arg(long, value_parser = priority)]
        priority: Option<TaskPriority>,
        /// An identity ID, or none to clear the assignee
        #[arg(short, long)]
        assignee: Option<Assignee>,
        #[arg(long = "desc")]
        description: Option<Body>,
    },
    /// Start a task and assign it to this clone's identity
    Pickup { task: TaskRef },
    /// Complete a task with a resolution
    Complete {
        task: TaskRef,
        /// DONE or WONTFIX
        #[arg(long, value_parser = resolution)]
        resolution: TaskResolution,
    },
    /// Put a completed task back in progress
    Reopen { task: TaskRef },
}

/// The value of `--assignee`: an identity, or `none` for no assignee.
#[derive(Debug, Clone)]
pub struct Assignee(pub Option<EntityId>);

#[derive(Debug, thiserror::Error)]
#[error("invalid assignee {0:?}. Use an identity ID, or none to clear the assignee.")]
pub struct InvalidAssignee(String);

impl FromStr for Assignee {
    type Err = InvalidAssignee;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        if input == "none" {
            return Ok(Self(None));
        }
        input
            .parse()
            .map(|id| Self(Some(id)))
            .map_err(|_| InvalidAssignee(input.to_owned()))
    }
}

static VOCABULARY: LazyLock<Vocabulary> = LazyLock::new(Vocabulary::format_1);

fn kind(input: &str) -> Result<TaskKind, UnknownValue> {
    VOCABULARY.parse_task_kind(input)
}

fn priority(input: &str) -> Result<TaskPriority, UnknownValue> {
    VOCABULARY.parse_task_priority(input)
}

fn status(input: &str) -> Result<TaskStatus, UnknownValue> {
    VOCABULARY.parse_task_status(input)
}

fn resolution(input: &str) -> Result<TaskResolution, UnknownValue> {
    VOCABULARY.parse_task_resolution(input)
}
