use std::{fmt::Display, path::Path};

use trail_board_git::GitBoard;
use trail_config::MinKeyLength;
use trail_output::Format;
use trail_repo_check::Checked;

use trail_board::TaskFilter;
use trail_task::{Changes, Draft};

use crate::{
    args::{Cli, Command, ProjectCommand, TaskCommand},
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
            let checked = check(&directory)?;
            let repository = checked.location().common_dir().to_owned();
            let (_, warning) = trail_board_git::init(checked, MinKeyLength::default(), (), notify)?;
            warn(warning);
            Ok(format.initialized(&repository))
        }
        Command::Project(command) => project(&directory, format, command),
        Command::Task(command) => task(&directory, format, command),
    }
}

fn project(directory: &Path, format: Format, command: ProjectCommand) -> Result<String, Error> {
    Ok(match command {
        ProjectCommand::Create {
            key,
            name,
            description,
            when_to_read,
        } => {
            let draft = trail_project::Draft::new(key, name, description, when_to_read, None)?;
            format.project(&open(directory)?.project_create(draft)?)
        }
        ProjectCommand::List => {
            let mut projects = open(directory)?.project_list()?;
            projects.sort_by_key(|project| project.key.as_ref().map(ToString::to_string));
            format.projects(&projects)
        }
        ProjectCommand::Show { key } => format.project(&open(directory)?.project_show(&key)?),
    })
}

fn task(directory: &Path, format: Format, command: TaskCommand) -> Result<String, Error> {
    let mut board = open(directory)?;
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
            format.task(&board.task_create(&project, parent.as_ref(), draft)?)
        }
        TaskCommand::Show { task } => format.task(&board.task_show(&task)?),
        TaskCommand::List {
            project,
            status,
            parent,
        } => {
            let mut tasks = board.task_list(TaskFilter {
                project: project.as_ref(),
                status: status.as_ref(),
                parent: parent.as_ref(),
            })?;
            tasks.sort_by(|a, b| (a.created_at, &a.key).cmp(&(b.created_at, &b.key)));
            format.tasks(&tasks)
        }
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
            format.task(&board.task_update(&task, changes)?)
        }
        TaskCommand::Pickup { task } => format.task(&board.task_pickup(&task)?),
        TaskCommand::Complete { task, resolution } => {
            format.task(&board.task_complete(&task, resolution)?)
        }
        TaskCommand::Reopen { task } => format.task(&board.task_reopen(&task)?),
    })
}

fn check(directory: &Path) -> Result<Checked, Error> {
    Ok(trail_repo_check::check(trail_discover::discover(
        directory,
    )?)?)
}

fn open(directory: &Path) -> Result<GitBoard<()>, Error> {
    let (board, warning) = trail_board_git::open(check(directory)?, (), notify)?;
    warn(warning);
    Ok(board)
}

fn notify(message: &dyn Display) {
    eprintln!("{message}");
}

fn warn(warning: Option<impl Display>) {
    if let Some(warning) = warning {
        eprintln!("Warning: {warning}");
    }
}
