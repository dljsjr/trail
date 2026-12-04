use std::{path::Path, rc::Rc, sync::Arc};

use trail_commands::Diagnostics;
use trail_commands_git::GitSession;
use trail_config::MinKeyLength;
use trail_files::TaskDirectory;
use trail_output::Format;
use trail_repository::Checked;
use trail_schema::Schema;

use trail_commands::{Assignee, TaskFilter};
use trail_task::{Changes, Draft};

use crate::{
    args::{Cli, Command, ProjectCommand, TaskCommand},
    error::Error,
};

/// Runs one command and returns the text that goes to stdout.
pub fn run(
    cli: Cli,
    diagnostics: Rc<dyn Diagnostics>,
    schema: Arc<Schema>,
) -> Result<String, Error> {
    let Cli {
        directory,
        format,
        command,
    } = cli;
    match command {
        Command::Init => {
            let (checked, task_files) = prepare(&directory)?;
            let repository = checked.common_dir().to_owned();
            trail_commands_git::init(
                checked,
                MinKeyLength::default(),
                task_files,
                diagnostics,
                schema,
            )?;
            Ok(format.initialized(&repository)?)
        }
        Command::Sync { remote, push } => {
            let (checked, task_files) = prepare(&directory)?;
            let report =
                trail_commands_git::sync(checked, task_files, remote, push, diagnostics, schema)?;
            Ok(format.synced(&report)?)
        }
        Command::Project(command) => {
            project(&mut open(&directory, diagnostics, schema)?, format, command)
        }
        Command::Task(command) => {
            task(&mut open(&directory, diagnostics, schema)?, format, command)
        }
    }
}

fn project(
    session: &mut GitSession<TaskDirectory>,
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
        ProjectCommand::List => format.projects(&session.project_list()?),
        ProjectCommand::Show { key } => format.project(&session.project_show(&key)?),
    }?)
}

fn task(
    session: &mut GitSession<TaskDirectory>,
    format: Format,
    command: TaskCommand,
) -> Result<String, Error> {
    Ok(match command {
        TaskCommand::Create {
            project,
            title,
            kind,
            parent,
            priority,
            description,
        } => {
            let draft = Draft {
                title,
                kind,
                priority,
                body: description,
            };
            format.task(
                &session.task_create(&project, parent.as_ref(), draft)?,
                session.schema(),
            )
        }
        TaskCommand::Show { task } => {
            format.task_show(&session.task_show(&task)?, session.schema())
        }
        TaskCommand::List {
            project,
            status,
            parent,
        } => format.tasks(
            &session.task_list(TaskFilter {
                project: project.as_ref(),
                status: status.as_ref(),
                parent: parent.as_ref(),
            })?,
            session.schema(),
        ),
        TaskCommand::History { task } => format.history(&session.task_history(&task)?),
        TaskCommand::Update {
            task,
            title,
            status,
            priority,
            assignee,
            unassign,
            description,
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
            format.task(&session.task_update(&task, changes)?, session.schema())
        }
        TaskCommand::Pickup { task } => format.task(&session.task_pickup(&task)?, session.schema()),
        TaskCommand::Complete { task, resolution } => {
            format.task(&session.task_complete(&task, resolution)?, session.schema())
        }
        TaskCommand::Reopen { task } => format.task(&session.task_reopen(&task)?, session.schema()),
    }?)
}

fn prepare(directory: &Path) -> Result<(Checked, TaskDirectory), Error> {
    let checked = trail_repository::open(directory)?;
    let task_files = TaskDirectory::for_working_tree(&checked);
    Ok((checked, task_files))
}

fn open(
    directory: &Path,
    diagnostics: Rc<dyn Diagnostics>,
    schema: Arc<Schema>,
) -> Result<GitSession<TaskDirectory>, Error> {
    let (checked, task_files) = prepare(directory)?;
    Ok(trail_commands_git::open(
        checked,
        task_files,
        diagnostics,
        schema,
    )?)
}
