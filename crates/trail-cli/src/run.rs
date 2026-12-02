use std::{error::Error as _, fmt::Display, iter, path::Path};

use trail_board_git::GitBoard;
use trail_config::MinKeyLength;
use trail_git_config::PruneExpireWarning;
use trail_opindex::SaveError;
use trail_output::Format;
use trail_render::Renderer;
use trail_repo_check::Checked;

use trail_board::{Notice, TaskFilter};
use trail_task::{Changes, Draft};

use crate::{
    advice::{Advice, advice, held_hint},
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
            let (checked, renderer) = prepare(&directory)?;
            let repository = checked.location().common_dir().to_owned();
            let (_, warning) = trail_board_git::init(
                checked,
                MinKeyLength::default(),
                renderer,
                notify,
                warn_unsaved,
            )?;
            warn(warning);
            Ok(format.initialized(&repository))
        }
        Command::Sync { remote } => {
            let (checked, renderer) = prepare(&directory)?;
            let report = trail_board_git::sync(
                checked,
                renderer,
                remote,
                notify,
                warn_unsaved,
                warn,
                report_notices,
            )?;
            Ok(format.synced(&report))
        }
        Command::Project(command) => {
            with_board(&directory, |board| project(board, format, command))
        }
        Command::Task(command) => with_board(&directory, |board| task(board, format, command)),
    }
}

fn project(
    board: &mut GitBoard<Renderer>,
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
            format.project(&board.project_create(draft)?)
        }
        ProjectCommand::List => format.projects(&board.project_list()?),
        ProjectCommand::Show { key } => format.project(&board.project_show(&key)?),
    })
}

fn task(
    board: &mut GitBoard<Renderer>,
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
            format.task(&board.task_create(&project, parent.as_ref(), draft)?)
        }
        TaskCommand::Show { task } => format.task_show(&board.task_show(&task)?),
        TaskCommand::List {
            project,
            status,
            parent,
        } => format.tasks(&board.task_list(TaskFilter {
            project: project.as_ref(),
            status: status.as_ref(),
            parent: parent.as_ref(),
        })?),
        TaskCommand::History { task } => format.history(&board.task_history(&task)?),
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

fn with_board(
    directory: &Path,
    command: impl FnOnce(&mut GitBoard<Renderer>) -> Result<String, Error>,
) -> Result<String, Error> {
    let mut board = open(directory)?;
    let result = command(&mut board);
    report_notices(board.take_notices());
    result
}

fn report_notices(notices: Vec<Notice>) {
    for notice in notices {
        match notice {
            Notice::Held { path, reason } => {
                eprintln!(
                    "Warning: Couldn't import an edit to a task file: {}.",
                    path.display()
                );
                let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(reason.as_ref());
                while let Some(error) = cause {
                    eprintln!("Caused by: {error}");
                    cause = error.source();
                }
                eprintln!("Hint: {}", held_hint(&reason));
            }
            Notice::Skipped { key, reason, .. } => eprintln!("Warning: `{key}` skipped: {reason}."),
        }
    }
}

fn prepare(directory: &Path) -> Result<(Checked, Renderer), Error> {
    let checked = trail_repo_check::check(trail_discover::discover(directory)?)?;
    let renderer = Renderer::for_working_tree(checked.location());
    Ok((checked, renderer))
}

fn open(directory: &Path) -> Result<GitBoard<Renderer>, Error> {
    let (checked, renderer) = prepare(directory)?;
    let (board, warning) = trail_board_git::open(checked, renderer, notify, warn_unsaved)?;
    warn(warning);
    Ok(board)
}

fn notify(message: &dyn Display) {
    eprintln!("{message}");
}

fn warn_unsaved(error: &SaveError) {
    eprintln!("Warning: {error}");
    for cause in iter::successors(error.source(), |&cause| cause.source()) {
        eprintln!("Caused by: {cause}");
    }
}

fn warn(warning: Option<PruneExpireWarning>) {
    if let Some(warning) = warning {
        eprintln!("Warning: {warning}");
        if let Some(Advice::Hint(hint)) = advice(&warning) {
            eprintln!("Hint: {hint}");
        }
    }
}
