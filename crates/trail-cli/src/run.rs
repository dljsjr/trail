use std::{path::Path, rc::Rc, sync::Arc};

use trail_commands::{Diagnostics, ImportMode};
use trail_commands_git::GitSession;
use trail_output::Format;
use trail_schema::Schema;

use trail_commands::{Assignee, MoveTo, TaskFilter};
use trail_task::{Changes, Draft};

use crate::{
    args::{Cli, Command, MoveDestination, ProjectCommand, TaskCommand},
    error::Error,
};

pub enum Output {
    Line(String),
    Raw(String),
    Silent,
}

/// Runs one command and returns the text that goes to stdout.
pub fn run(
    cli: Cli,
    diagnostics: Rc<dyn Diagnostics>,
    schema: Arc<Schema>,
) -> Result<Output, Error> {
    let Cli {
        directory,
        format,
        command,
    } = cli;
    match command {
        Command::Init => {
            let checked = trail_repository::open(&directory)?;
            let repository = checked.common_dir().to_owned();
            trail_commands_git::init(checked, diagnostics, schema)?;
            Ok(Output::Line(format.initialized(&repository)?))
        }
        Command::Sync { remote, push } => {
            let checked = trail_repository::open(&directory)?;
            let report = trail_commands_git::sync(checked, remote, push, diagnostics, schema)?;
            Ok(Output::Line(format.synced(&report)?))
        }
        Command::ImportLegacy {
            dry_run,
            source,
            commit,
            path,
        } => {
            let mut session = open(&directory, diagnostics, schema)?;
            let snapshot = trail_legacy::read(&directory.join(source), commit, &path)?;
            let mode = if dry_run {
                ImportMode::Preview
            } else {
                ImportMode::Publish
            };
            Ok(Output::Line(format.imported(
                &session.import_legacy(&snapshot, mode)?,
                mode,
            )?))
        }
        Command::Skill { command } => Ok(Output::Line(crate::skill::run(
            &directory, format, command,
        )?)),
        Command::Project(command) => {
            project(&mut open(&directory, diagnostics, schema)?, format, command).map(Output::Line)
        }
        Command::Task(command) => {
            task(&mut open(&directory, diagnostics, schema)?, format, command).map(Output::Line)
        }
        Command::Md(command) => crate::md::run(&directory, diagnostics, schema, command),
    }
}

fn project(
    session: &mut GitSession,
    format: Format,
    command: ProjectCommand,
) -> Result<String, Error> {
    Ok(match command {
        ProjectCommand::Create {
            key,
            name,
            description,
            when_to_read,
        } => {
            let draft = trail_project::Draft::new(key, name, description, when_to_read);
            format.project(&session.project_create(draft)?)
        }
        ProjectCommand::Update {
            project,
            new_key,
            name,
        } => format.project(&session.project_update(&project, new_key, name)?),
        ProjectCommand::List => match format {
            Format::Text => Ok(trail_output::project_rows(&session.project_list_rows()?)),
            Format::Json => trail_output::project_list_json(&session.project_list()?),
        },
        ProjectCommand::Show { key } => format.project(&session.project_show(&key)?),
    }?)
}

fn task(session: &mut GitSession, format: Format, command: TaskCommand) -> Result<String, Error> {
    Ok(match command {
        TaskCommand::Create {
            project,
            title,
            kind,
            parent,
            priority,
            description,
            relations,
        } => {
            let draft = Draft {
                title,
                kind,
                priority,
                body: description,
            };
            format.task(
                &session.task_create(&project, parent.as_ref(), draft, relations.into())?,
                session.schema(),
            )
        }
        TaskCommand::Show { task } => {
            format.task_show(&session.task_show(&task)?, session.schema())
        }
        TaskCommand::List(list) => {
            let filter = TaskFilter {
                project: list.project.as_ref(),
                status: list.status.as_ref(),
                parent: list.parent.as_ref(),
                search: list.search.as_ref(),
            };
            match format {
                Format::Text => Ok(trail_output::task_rows(&session.task_list_rows(filter)?)),
                Format::Json => {
                    trail_output::task_list_json(&session.task_list(filter)?, session.schema())
                }
            }
        }
        TaskCommand::History { task } => format.history(&session.task_history(&task)?),
        TaskCommand::Update {
            task,
            title,
            status,
            priority,
            assignee,
            unassign,
            description,
            relations,
        } => {
            let changes = Changes {
                title,
                status,
                priority,
                assignee: if unassign {
                    Some(Assignee::Unassign)
                } else {
                    assignee.map(Assignee::Name)
                },
                body: description,
            };
            format.task(
                &session.task_update(&task, changes, relations.into())?,
                session.schema(),
            )
        }
        TaskCommand::Pickup { task } => format.task(&session.task_pickup(&task)?, session.schema()),
        TaskCommand::Complete { task, resolution } => {
            format.task(&session.task_complete(&task, resolution)?, session.schema())
        }
        TaskCommand::Reopen { task } => format.task(&session.task_reopen(&task)?, session.schema()),
        TaskCommand::Move(request) => {
            let destination = match &request.destination {
                MoveDestination::Project(key) => MoveTo::Project(key),
                MoveDestination::Parent(parent) => MoveTo::Parent(parent),
            };
            format.task(
                &session.task_move(&request.task, destination)?,
                session.schema(),
            )
        }
    }?)
}

fn open(
    directory: &Path,
    diagnostics: Rc<dyn Diagnostics>,
    schema: Arc<Schema>,
) -> Result<GitSession, Error> {
    let checked = trail_repository::open(directory)?;
    Ok(trail_commands_git::open(checked, diagnostics, schema)?)
}
