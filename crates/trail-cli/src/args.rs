use std::{ffi::OsStr, path::PathBuf, str::FromStr, sync::Arc};

use clap::{
    ArgMatches, Args, FromArgMatches, Subcommand,
    builder::{NonEmptyStringValueParser, PossibleValue, StringValueParser, TypedValueParser},
    error::ErrorKind,
};
use trail_commands::Query;
use trail_keys::{InvalidTaskRef, ProjectKey, ProjectRef, TaskRef};
use trail_layout::RemoteName;
use trail_object_id::ObjectId;
use trail_one_line::{OneLine, Title};
use trail_output::Format;
use trail_schema::{Schema, TaskKind, TaskPriority, TaskResolution, TaskStatus, UnknownValue};
use trail_task::Body;

#[derive(Debug, Args)]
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
    /// Import tasks from a committed legacy Trail snapshot
    ImportLegacy {
        /// Validate the snapshot without writing anything
        #[arg(long)]
        dry_run: bool,
        /// Repository that holds the legacy snapshot
        #[arg(long, value_name = "REPO")]
        source: PathBuf,
        /// Full Git commit ID of the source snapshot
        #[arg(long, value_name = "SHA")]
        commit: ObjectId,
        /// Task directory relative to the source commit
        #[arg(long, value_name = "PATH")]
        path: PathBuf,
    },
    /// Print or install the agent skill that matches this binary
    Skill {
        #[command(subcommand)]
        command: Option<crate::skill::Command>,
    },
    /// Create, list, show, and update projects
    #[command(subcommand)]
    Project(ProjectCommand),
    /// Create, show, list, and change tasks
    #[command(name = TASK, subcommand)]
    Task(TaskCommand),
    /// Read or change tasks as Markdown
    #[command(subcommand)]
    Md(crate::md::Command),
}

const TASK: &str = "task";
const CREATE: &str = "create";
const LIST: &str = "list";
const UPDATE: &str = "update";
const COMPLETE: &str = "complete";
const KIND: &str = "kind";
const PRIORITY: &str = "priority";
const STATUS: &str = "status";
const RESOLUTION: &str = "resolution";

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
    /// Change a project's key or name
    #[command(group(clap::ArgGroup::new("fields").args(["new_key", "name"]).required(true).multiple(true)))]
    Update {
        /// The project key or full ID
        project: ProjectRef,
        /// The new project key
        #[arg(long = "key", value_name = "NEW_KEY")]
        new_key: Option<ProjectKey>,
        /// The new project name
        #[arg(long)]
        name: Option<OneLine>,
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
    #[command(name = CREATE)]
    Create {
        /// The project key, for example APP
        #[arg(short, long)]
        project: ProjectKey,
        /// The task title
        #[arg(short, long)]
        title: Title,
        /// The kind
        #[arg(id = KIND, short, long, value_parser = StringValueParser::new())]
        kind: Option<TaskKind>,
        /// The parent task, for a subtask
        #[arg(long)]
        parent: Option<TaskRef>,
        /// The priority
        #[arg(id = PRIORITY, long, value_parser = StringValueParser::new())]
        priority: Option<TaskPriority>,
        /// The task description
        #[arg(long = "desc")]
        description: Option<Body>,
        #[command(flatten)]
        relations: RelationArgs,
    },
    /// Show a task
    Show {
        #[arg(help = TASK_HELP)]
        task: TaskRef,
    },
    /// List tasks, oldest first unless ranked by relevance
    #[command(name = LIST)]
    List(TaskList),
    /// Show a task's changes, oldest first
    History {
        #[arg(help = TASK_HELP)]
        task: TaskRef,
    },
    /// Change fields of a task
    #[command(name = UPDATE)]
    Update {
        #[arg(help = TASK_HELP)]
        task: TaskRef,
        /// The new title
        #[arg(short, long)]
        title: Option<Title>,
        /// The new status
        #[arg(id = STATUS, short, long, value_parser = StringValueParser::new())]
        status: Option<TaskStatus>,
        /// The new priority
        #[arg(id = PRIORITY, long, value_parser = StringValueParser::new())]
        priority: Option<TaskPriority>,
        /// The identity name or ID to assign
        #[arg(short, long, value_name = "NAME")]
        assignee: Option<String>,
        /// Leave the task unassigned
        #[arg(long, conflicts_with = "assignee")]
        unassign: bool,
        /// The new task description
        #[arg(long = "desc")]
        description: Option<Body>,
        #[command(flatten)]
        relations: RelationArgs,
    },
    /// Start a task and assign it to you
    Pickup {
        #[arg(help = TASK_HELP)]
        task: TaskRef,
    },
    /// Complete a task with a resolution
    #[command(name = COMPLETE)]
    Complete {
        #[arg(help = TASK_HELP)]
        task: TaskRef,
        /// How the task ended
        #[arg(id = RESOLUTION, long, value_parser = StringValueParser::new())]
        resolution: TaskResolution,
    },
    /// Put a completed task back in progress
    Reopen {
        #[arg(help = TASK_HELP)]
        task: TaskRef,
    },
    /// Move a task to a project or under another task
    Move(TaskMove),
}

#[derive(Debug)]
pub struct TaskMove {
    pub task: TaskRef,
    pub destination: MoveDestination,
}

#[derive(Debug)]
pub enum MoveDestination {
    Project(ProjectKey),
    Parent(TaskRef),
}

#[derive(Args)]
#[command(group(clap::ArgGroup::new("destination").args(["project", "parent"]).required(true)))]
struct MoveArgs {
    #[arg(help = TASK_HELP)]
    task: TaskRef,
    /// Move to the top level of this project
    #[arg(long, value_name = "KEY")]
    project: Option<ProjectKey>,
    /// Move under this task
    #[arg(long, value_name = "TASK")]
    parent: Option<TaskRef>,
}

impl Args for TaskMove {
    fn augment_args(command: clap::Command) -> clap::Command {
        MoveArgs::augment_args(command)
    }

    fn augment_args_for_update(command: clap::Command) -> clap::Command {
        MoveArgs::augment_args_for_update(command)
    }
}

impl FromArgMatches for TaskMove {
    fn from_arg_matches(matches: &ArgMatches) -> Result<Self, clap::Error> {
        let MoveArgs {
            task,
            project,
            parent,
        } = MoveArgs::from_arg_matches(matches)?;
        let destination = match (project, parent) {
            (Some(project), None) => MoveDestination::Project(project),
            (None, Some(parent)) => MoveDestination::Parent(parent),
            _ => {
                return Err(clap::Error::raw(
                    ErrorKind::ValueValidation,
                    "use exactly one of --project or --parent",
                ));
            }
        };
        Ok(Self { task, destination })
    }

    fn update_from_arg_matches(&mut self, matches: &ArgMatches) -> Result<(), clap::Error> {
        *self = Self::from_arg_matches(matches)?;
        Ok(())
    }
}

#[derive(Debug, Args)]
pub struct RelationArgs {
    /// Blocking task keys or IDs, separated by commas
    #[arg(long, value_name = "KEYS")]
    blocked_by: Option<PeerList>,
    /// Dependency task keys or IDs, separated by commas
    #[arg(long, value_name = "KEYS")]
    depends_on: Option<PeerList>,
    /// Related task keys or IDs, separated by commas
    #[arg(long, value_name = "KEYS")]
    related: Option<PeerList>,
}

impl From<RelationArgs> for trail_commands::TaskRelations {
    fn from(args: RelationArgs) -> Self {
        Self {
            blocked_by: args.blocked_by.map(|list| list.0),
            depends_on: args.depends_on.map(|list| list.0),
            related: args.related.map(|list| list.0),
        }
    }
}

#[derive(Debug, Clone)]
struct PeerList(Vec<TaskRef>);

impl FromStr for PeerList {
    type Err = InvalidTaskRef;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        if input.is_empty() {
            return Ok(Self(Vec::new()));
        }
        input
            .split(',')
            .map(|peer| peer.trim().parse())
            .collect::<Result<_, _>>()
            .map(Self)
    }
}

#[derive(Debug)]
pub struct TaskList {
    pub project: Option<ProjectKey>,
    pub status: Option<TaskStatus>,
    pub parent: Option<TaskRef>,
    pub search: Option<Query>,
}

#[derive(Args)]
struct ListArgs {
    /// Only tasks in this project
    #[arg(short, long)]
    project: Option<ProjectKey>,
    /// Only tasks with this status
    #[arg(id = STATUS, short, long, value_parser = StringValueParser::new())]
    status: Option<TaskStatus>,
    /// Only subtasks of this task
    #[arg(long)]
    parent: Option<TaskRef>,
    /// Search task text and rank matches by relevance
    #[arg(short = 'q', long, value_name = "TEXT", value_parser = NonEmptyStringValueParser::new())]
    search: Option<String>,
    /// Match a case-insensitive Rust regular expression instead
    #[arg(long, requires = "search")]
    regex: bool,
}

impl Args for TaskList {
    fn augment_args(command: clap::Command) -> clap::Command {
        ListArgs::augment_args(command)
    }

    fn augment_args_for_update(command: clap::Command) -> clap::Command {
        ListArgs::augment_args_for_update(command)
    }
}

impl FromArgMatches for TaskList {
    fn from_arg_matches(matches: &ArgMatches) -> Result<Self, clap::Error> {
        let args = ListArgs::from_arg_matches(matches)?;
        let search = match args.search {
            Some(input) if args.regex => {
                Some(Query::regex(&input).map_err(|error| {
                    clap::Error::raw(
                        ErrorKind::ValueValidation,
                        format!(
                            "invalid value '{}' for '--search <TEXT>': must be a valid Rust regular expression\n\n{error}",
                            input.escape_debug(),
                        ),
                    )
                })?)
            }
            Some(input) => Some(Query::text(&input)),
            None => None,
        };
        Ok(Self {
            project: args.project,
            status: args.status,
            parent: args.parent,
            search,
        })
    }

    fn update_from_arg_matches(&mut self, matches: &ArgMatches) -> Result<(), clap::Error> {
        *self = Self::from_arg_matches(matches)?;
        Ok(())
    }
}

impl Cli {
    pub fn parse(schema: &Arc<Schema>) -> Self {
        let mut command = Self::command(schema);
        let mut matches = command.get_matches_mut();
        let cli = Self::from_arg_matches_mut(&mut matches)
            .unwrap_or_else(|error| error.format(&mut command).exit());
        if cli.format == Format::Json && matches!(cli.command, Command::Md(_)) {
            command
                .error(
                    ErrorKind::ValueValidation,
                    "invalid value 'json' for '--format <FORMAT>': must be 'text' for Markdown commands",
                )
                .exit();
        }
        cli
    }

    fn command(schema: &Arc<Schema>) -> clap::Command {
        let status = vocabulary(
            schema,
            schema.task_statuses(),
            TaskStatus::as_str,
            Schema::parse_task_status,
        );
        let priority = vocabulary(
            schema,
            schema.task_priorities(),
            TaskPriority::as_str,
            Schema::parse_task_priority,
        );
        let kind = vocabulary(
            schema,
            schema.task_kinds(),
            TaskKind::as_str,
            Schema::parse_task_kind,
        );
        let resolution = vocabulary(
            schema,
            schema.task_resolutions(),
            TaskResolution::as_str,
            Schema::parse_task_resolution,
        );
        let create_priority = format!(
            "The priority [default: {}]",
            schema.default_task_priority().as_str()
        );
        let create_kind = format!(
            "The kind [default: {} with --parent, otherwise {}]",
            schema.default_task_kind(true).as_str(),
            schema.default_task_kind(false).as_str(),
        );
        let command = clap::Command::new("trail")
            .version(env!("CARGO_PKG_VERSION"))
            .about("A task tracker that keeps its tasks in Git");
        Self::augment_args(command).mut_subcommand(TASK, |task| {
            task.mut_subcommand(CREATE, |create| {
                create
                    .mut_arg(KIND, |arg| arg.help(create_kind).value_parser(kind))
                    .mut_arg(PRIORITY, |arg| {
                        arg.help(create_priority).value_parser(priority.clone())
                    })
            })
            .mut_subcommand(LIST, |list| {
                list.mut_arg(STATUS, |arg| arg.value_parser(status.clone()))
            })
            .mut_subcommand(UPDATE, |update| {
                update
                    .mut_arg(STATUS, |arg| arg.value_parser(status))
                    .mut_arg(PRIORITY, |arg| arg.value_parser(priority))
            })
            .mut_subcommand(COMPLETE, |complete| {
                complete.mut_arg(RESOLUTION, |arg| arg.value_parser(resolution))
            })
        })
    }
}

fn vocabulary<T: Clone + Send + Sync + 'static>(
    schema: &Arc<Schema>,
    values: &[T],
    spelling: fn(&T) -> &str,
    parse: fn(&Schema, &str) -> Result<T, UnknownValue>,
) -> impl TypedValueParser<Value = T> {
    let choices = values
        .iter()
        .map(|value| PossibleValue::new(spelling(value).to_owned()))
        .collect();
    let schema = Arc::clone(schema);
    Vocabulary {
        choices,
        parser: StringValueParser::new().try_map(move |input: String| parse(&schema, &input)),
    }
}

#[derive(Clone)]
struct Vocabulary<P> {
    choices: Vec<PossibleValue>,
    parser: P,
}

impl<P: TypedValueParser> TypedValueParser for Vocabulary<P> {
    type Value = P::Value;

    fn parse_ref(
        &self,
        cmd: &clap::Command,
        arg: Option<&clap::Arg>,
        value: &OsStr,
    ) -> Result<Self::Value, clap::Error> {
        self.parser.parse_ref(cmd, arg, value)
    }

    fn possible_values(&self) -> Option<Box<dyn Iterator<Item = PossibleValue> + '_>> {
        Some(Box::new(self.choices.iter().cloned()))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use clap::Command;
    use trail_schema::Schema;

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
        let mut cli = Cli::command(&Arc::new(Schema::format_1()));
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
