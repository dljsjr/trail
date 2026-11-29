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
    /// Set up Trail in this repository
    Init,
    /// Create, list, and show projects
    #[command(subcommand)]
    Project(ProjectCommand),
    /// Create, show, list, and change tasks
    #[command(subcommand)]
    Task(TaskCommand),
}

const TASK_HELP: &str = "The task key, such as APP-9dv4, or the task ID";

#[derive(Debug, Subcommand)]
pub enum ProjectCommand {
    /// Create a project
    Create {
        /// The project key: 2 to 16 uppercase letters or digits, for example APP
        key: ProjectKey,
        /// The project name, on one line
        #[arg(long)]
        name: OneLine,
        /// A short description, on one line
        #[arg(long)]
        description: Option<OneLine>,
        /// A note about when to read this project, on one line
        #[arg(long)]
        when_to_read: Option<OneLine>,
    },
    /// List the projects
    List,
    /// Show one project
    Show {
        /// The project key, for example APP
        key: ProjectKey,
    },
}

#[derive(Debug, Subcommand)]
pub enum TaskCommand {
    /// Create a task, bug, or subtask
    Create {
        /// The key of the project that gets the task, for example APP
        #[arg(short, long)]
        project: ProjectKey,
        /// The task title, on one line
        #[arg(short, long)]
        title: Title,
        /// TASK, BUG, or SUBTASK. The default is SUBTASK with --parent, and TASK without it
        #[arg(short, long, value_parser = kind)]
        kind: Option<TaskKind>,
        /// The task that this subtask belongs to
        #[arg(long)]
        parent: Option<TaskRef>,
        /// LOW, MEDIUM, or HIGH. The default is MEDIUM
        #[arg(long, value_parser = priority)]
        priority: Option<TaskPriority>,
        /// The task description
        #[arg(long = "desc")]
        description: Option<Body>,
    },
    /// Show one task
    Show {
        #[arg(help = TASK_HELP)]
        task: TaskRef,
    },
    /// List tasks, oldest first
    List {
        /// Show only the tasks of this project
        #[arg(short, long)]
        project: Option<ProjectKey>,
        /// Show only the tasks with this status: NOT STARTED, IN PROGRESS, NEEDS REVIEW, or COMPLETE
        #[arg(short, long, value_parser = status)]
        status: Option<TaskStatus>,
        /// Show only the subtasks of this task
        #[arg(long)]
        parent: Option<TaskRef>,
    },
    /// Change fields of a task
    Update {
        #[arg(help = TASK_HELP)]
        task: TaskRef,
        /// The new title, on one line
        #[arg(short, long)]
        title: Option<Title>,
        /// The new status: NOT STARTED, IN PROGRESS, NEEDS REVIEW, or COMPLETE
        #[arg(short, long, value_parser = status)]
        status: Option<TaskStatus>,
        /// The new priority: LOW, MEDIUM, or HIGH
        #[arg(long, value_parser = priority)]
        priority: Option<TaskPriority>,
        /// The ID of the identity to assign, or none to remove the assignee
        #[arg(short, long)]
        assignee: Option<Assignee>,
        /// The new task description
        #[arg(long = "desc")]
        description: Option<Body>,
    },
    /// Start a task and assign it to your identity
    Pickup {
        #[arg(help = TASK_HELP)]
        task: TaskRef,
    },
    /// Complete a task with a resolution
    Complete {
        #[arg(help = TASK_HELP)]
        task: TaskRef,
        /// How the task ended: DONE or WONTFIX
        #[arg(long, value_parser = resolution)]
        resolution: TaskResolution,
    },
    /// Put a completed task back in progress
    Reopen {
        #[arg(help = TASK_HELP)]
        task: TaskRef,
    },
}

/// The value of `--assignee`: an identity, or `none` for no assignee.
#[derive(Debug, Clone)]
pub struct Assignee(pub Option<EntityId>);

#[derive(Debug, thiserror::Error)]
#[error("{0:?} is not an identity ID. Use the ID of an identity, or none to remove the assignee.")]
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
