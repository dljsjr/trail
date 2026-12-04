use std::{error::Error as _, fmt::Display, iter, path::Path};

use trail_commands_git::GitSession;
use trail_config::MinKeyLength;
use trail_files::TaskDirectory;
use trail_git_config::PruneExpireWarning;
use trail_opindex::SaveError;
use trail_output::Format;
use trail_repo_check::Checked;

use trail_commands::TaskFilter;
use trail_task::{Changes, Draft};

use crate::{
    advice::{Advice, advice},
    args::{Cli, Command, ProjectCommand, TaskCommand},
    console,
    error::Error,
};

/// Runs one command and returns the text that goes to stdout.
pub fn run(cli: Cli) -> Result<String, Error> {
    let Cli {
        directory,
        format,
        command,
    } = cli;
    match command {
        Command::Init => {
            let (checked, task_files) = prepare(&directory)?;
            let repository = checked.location().common_dir().to_owned();
            let (_, warning) = trail_commands_git::init(
                checked,
                MinKeyLength::default(),
                task_files,
                notify,
                warn_unsaved,
            )?;
            warn(warning);
            Ok(format.initialized(&repository))
        }
        Command::Sync { remote, push } => {
            let (checked, task_files) = prepare(&directory)?;
            let report = trail_commands_git::sync(
                checked,
                task_files,
                remote,
                push,
                notify,
                warn_unsaved,
                warn,
            )?;
            Ok(format.synced(&report))
        }
        Command::Project(command) => project(&mut open(&directory)?, format, command),
        Command::Task(command) => task(&mut open(&directory)?, format, command),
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
            let draft = trail_project::Draft::new(key, name, description, when_to_read, None);
            format.project(&session.project_create(draft)?)
        }
        ProjectCommand::List => format.projects(&session.project_list()?),
        ProjectCommand::Show { key } => format.project(&session.project_show(&key)?),
    })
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
            format.task(&session.task_create(&project, parent.as_ref(), draft)?)
        }
        TaskCommand::Show { task } => format.task_show(&session.task_show(&task)?),
        TaskCommand::List {
            project,
            status,
            parent,
        } => format.tasks(&session.task_list(TaskFilter {
            project: project.as_ref(),
            status: status.as_ref(),
            parent: parent.as_ref(),
        })?),
        TaskCommand::History { task } => format.history(&session.task_history(&task)?),
        TaskCommand::Update {
            task,
            title,
            status,
            priority,
            assignee,
            description,
        } => {
            let changes = Changes {
                title,
                status,
                priority,
                assignee: assignee.map(|assignee| assignee.0),
                body: description,
            };
            format.task(&session.task_update(&task, changes)?)
        }
        TaskCommand::Pickup { task } => format.task(&session.task_pickup(&task)?),
        TaskCommand::Complete { task, resolution } => {
            format.task(&session.task_complete(&task, resolution)?)
        }
        TaskCommand::Reopen { task } => format.task(&session.task_reopen(&task)?),
    })
}

fn prepare(directory: &Path) -> Result<(Checked, TaskDirectory), Error> {
    let checked = trail_repo_check::check(trail_discover::discover(directory)?)?;
    let task_files = TaskDirectory::for_working_tree(checked.location());
    Ok((checked, task_files))
}

fn open(directory: &Path) -> Result<GitSession<TaskDirectory>, Error> {
    let (checked, task_files) = prepare(directory)?;
    let (session, warning) = trail_commands_git::open(checked, task_files, notify, warn_unsaved)?;
    warn(warning);
    Ok(session)
}

fn notify(message: &dyn Display) {
    console::write(&format!("{message}\n"));
}

fn warn_unsaved(error: &SaveError) {
    let mut report = format!("Warning: {error}\n");
    for cause in iter::successors(error.source(), |&cause| cause.source()) {
        report.push_str(&format!("Caused by: {cause}\n"));
    }
    console::write(&report);
}

fn warn(warning: Option<PruneExpireWarning>) {
    if let Some(warning) = warning {
        let mut report = format!("Warning: {warning}\n");
        if let Some(Advice::Hint(hint)) = advice(&warning) {
            report.push_str(&format!("Hint: {hint}\n"));
        }
        console::write(&report);
    }
}
