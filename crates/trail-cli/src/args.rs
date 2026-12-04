use std::{path::PathBuf, str::FromStr, sync::LazyLock};

use clap::{Parser, Subcommand};
use trail_id::EntityId;
use trail_keys::{ProjectKey, TaskRef};
use trail_layout::RemoteName;
use trail_one_line::OneLine;
use trail_output::Format;
use trail_schema::{Schema, TaskKind, TaskPriority, TaskResolution, TaskStatus, UnknownValue};
use trail_task::{Body, Title};

#[derive(Debug, Parser)]
#[command(
    name = "trail",
    version,
    about = "A task tracker that keeps its tasks in Git"
)]
pub struct Cli {
    /// Run as if Trail was started in <DIR>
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
    /// Bring in Trail data from Git remotes, and share it with --push
    Sync {
        /// Fetch from this Git remote instead [default: the Git setting trail.fetch, or origin]
        remote: Option<RemoteName>,
        /// Also push to the Git remote in the Git setting trail.push [default: origin]
        #[arg(long)]
        push: bool,
    },
    /// Create, list, and show projects
    #[command(subcommand)]
    Project(ProjectCommand),
    /// Create, show, list, and change tasks
    #[command(subcommand)]
    Task(TaskCommand),
}

const TASK_HELP: &str = "The task key (APP-9dv4) or ID";

#[derive(Debug, Subcommand)]
pub enum ProjectCommand {
    /// Create a project
    Create {
        /// The project key, for example APP
        key: ProjectKey,
        /// The project name
        #[arg(long)]
        name: OneLine,
        /// A short description
        #[arg(long)]
        description: Option<OneLine>,
        /// When to read this project, for example "Use for release work"
        #[arg(long)]
        when_to_read: Option<OneLine>,
    },
    /// List projects
    List,
    /// Show a project
    Show {
        /// The project key, for example APP
        key: ProjectKey,
    },
}

#[derive(Debug, Subcommand)]
pub enum TaskCommand {
    /// Create a task, bug, or subtask
    Create {
        /// The project key, for example APP
        #[arg(short, long)]
        project: ProjectKey,
        /// The task title
        #[arg(short, long)]
        title: Title,
        /// The kind: TASK, BUG, or SUBTASK [default: SUBTASK with --parent, otherwise TASK]
        #[arg(short, long, value_parser = kind)]
        kind: Option<TaskKind>,
        /// The parent task, for a subtask
        #[arg(long)]
        parent: Option<TaskRef>,
        /// The priority: LOW, MEDIUM, or HIGH [default: MEDIUM]
        #[arg(long, value_parser = priority)]
        priority: Option<TaskPriority>,
        /// The task description
        #[arg(long = "desc")]
        description: Option<Body>,
    },
    /// Show a task
    Show {
        #[arg(help = TASK_HELP)]
        task: TaskRef,
    },
    /// List tasks, oldest first
    List {
        /// Only tasks in this project
        #[arg(short, long)]
        project: Option<ProjectKey>,
        /// Only tasks with this status: NOT STARTED, IN PROGRESS, NEEDS REVIEW, or COMPLETE
        #[arg(short, long, value_parser = status)]
        status: Option<TaskStatus>,
        /// Only subtasks of this task
        #[arg(long)]
        parent: Option<TaskRef>,
    },
    /// Show a task's changes, oldest first
    History {
        #[arg(help = TASK_HELP)]
        task: TaskRef,
    },
    /// Change fields of a task
    Update {
        #[arg(help = TASK_HELP)]
        task: TaskRef,
        /// The new title
        #[arg(short, long)]
        title: Option<Title>,
        /// The new status: NOT STARTED, IN PROGRESS, NEEDS REVIEW, or COMPLETE
        #[arg(short, long, value_parser = status)]
        status: Option<TaskStatus>,
        /// The new priority: LOW, MEDIUM, or HIGH
        #[arg(long, value_parser = priority)]
        priority: Option<TaskPriority>,
        /// The identity ID to assign, or "none" to unassign
        #[arg(short, long)]
        assignee: Option<Assignee>,
        /// The new task description
        #[arg(long = "desc")]
        description: Option<Body>,
    },
    /// Start a task and assign it to you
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
#[error("must be an identity ID, or 'none' to unassign")]
pub struct InvalidAssignee;

impl FromStr for Assignee {
    type Err = InvalidAssignee;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        if input == "none" {
            return Ok(Self(None));
        }
        input
            .parse()
            .map(|id| Self(Some(id)))
            .map_err(|_| InvalidAssignee)
    }
}

static SCHEMA: LazyLock<Schema> = LazyLock::new(Schema::format_1);

fn kind(input: &str) -> Result<TaskKind, UnknownValue> {
    SCHEMA.parse_task_kind(input)
}

fn priority(input: &str) -> Result<TaskPriority, UnknownValue> {
    SCHEMA.parse_task_priority(input)
}

fn status(input: &str) -> Result<TaskStatus, UnknownValue> {
    SCHEMA.parse_task_status(input)
}

fn resolution(input: &str) -> Result<TaskResolution, UnknownValue> {
    SCHEMA.parse_task_resolution(input)
}

#[cfg(test)]
mod tests {
    use clap::{Command, CommandFactory};

    use super::Cli;

    /// `command` and every command below it, each with the words that name it.
    fn walk(command: &Command, name: String, found: &mut Vec<(String, Command)>) {
        for below in command.get_subcommands() {
            walk(below, format!("{name} {}", below.get_name()), found);
        }
        found.push((name, command.clone()));
    }

    #[test]
    fn every_command_and_argument_in_the_help_has_a_description() {
        let mut cli = Cli::command();
        cli.build();
        let mut commands = Vec::new();
        walk(&cli, "trail".to_owned(), &mut commands);

        let names: Vec<_> = commands.iter().map(|(name, _)| name.as_str()).collect();
        for expected in ["trail sync", "trail task history", "trail project show"] {
            assert!(names.contains(&expected), "{names:?}");
        }
        for (name, command) in &commands {
            let described = |text: Option<&clap::builder::StyledStr>| {
                text.is_some_and(|text| !text.to_string().trim().is_empty())
            };
            assert!(
                described(command.get_about()),
                "no description for `{name}`"
            );
            for argument in command.get_arguments() {
                assert!(
                    described(argument.get_help()),
                    "no description for `{name}` argument `{}`",
                    argument.get_id()
                );
            }
        }
    }
}
