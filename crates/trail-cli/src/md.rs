use std::{
    env,
    error::Error as StdError,
    fmt,
    fs::{self, File, OpenOptions, Permissions},
    io::{self, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{self, Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use tempfile::TempDir;
use trail_commands::{Diagnostics, ExportDocument};
use trail_commands_git::GitSession;
use trail_keys::TaskRef;
use trail_recovery::{Recover, Recovery};
use trail_schema::Schema;

use crate::{
    advice::{Advice, command_advice, retained_draft},
    run::Output,
};

#[derive(Debug, clap::Subcommand)]
pub enum Command {
    /// Print one task as Markdown
    Show {
        /// The task key (APP-9dv4) or ID
        task: TaskRef,
    },
    /// Open one task in an editor and apply its changes
    Edit {
        /// The task key (APP-9dv4) or ID
        task: TaskRef,
        /// The editor executable [default: VISUAL or EDITOR]
        #[arg(long, value_name = "PATH")]
        editor: Option<PathBuf>,
    },
    /// Export all tasks as Markdown in a new directory
    Export {
        /// New destination directory
        destination: PathBuf,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Export(ExportError),
    #[error("Couldn't create the Markdown draft")]
    Create(#[source] io::Error),
    #[error(transparent)]
    SelectEditor(#[from] trail_editor::SelectError),
    #[error(transparent)]
    Draft(DraftError),
}

#[derive(Debug, thiserror::Error)]
#[error("Couldn't write the Markdown export: {path}")]
pub struct ExportError {
    path: PathBuf,
    #[source]
    source: io::Error,
}

#[derive(Debug)]
pub struct DraftError {
    task: TaskRef,
    failure: DraftFailure,
}

#[derive(Debug)]
enum DraftFailure {
    Retained {
        path: PathBuf,
        source: RetainedFailure,
    },
    Read(ReadFailure),
}

#[derive(Debug, thiserror::Error)]
enum RetainedFailure {
    #[error(transparent)]
    Editor(#[from] trail_editor::Error),
    #[error(transparent)]
    Apply(Box<trail_commands::Error>),
}

#[derive(Debug, thiserror::Error)]
#[error("Couldn't read the Markdown draft: {path}")]
struct ReadFailure {
    path: PathBuf,
    #[source]
    source: io::Error,
}

impl fmt::Display for DraftError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Couldn't finish editing task `{}`", self.task)
    }
}

impl StdError for DraftError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match &self.failure {
            DraftFailure::Read(source) => Some(source),
            DraftFailure::Retained { source, .. } => Some(source),
        }
    }
}

impl DraftError {
    fn apply_error(&self) -> Option<&trail_commands::Error> {
        match &self.failure {
            DraftFailure::Retained {
                source: RetainedFailure::Apply(error),
                ..
            } => Some(error),
            _ => None,
        }
    }

    pub(crate) fn advice(&self) -> (Option<Advice>, Option<String>) {
        match &self.failure {
            DraftFailure::Retained { path, .. } => (
                self.apply_error().and_then(command_advice),
                Some(retained_draft(path)),
            ),
            DraftFailure::Read(_) => (None, None),
        }
    }
}

impl Recover for Error {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::Draft(error) => error.apply_error().and_then(Recover::recovery),
            _ => None,
        }
    }
}

pub fn run(
    directory: &Path,
    diagnostics: Rc<dyn Diagnostics>,
    schema: Arc<Schema>,
    command: Command,
) -> Result<Output, crate::Error> {
    let checked = trail_repository::open(directory)?;
    let mut session = trail_commands_git::open(checked, diagnostics, schema)?;
    match command {
        Command::Show { task } => Ok(Output::Raw(session.md_show(&task)?)),
        Command::Edit { task, editor } => edit(&mut session, directory, task, editor),
        Command::Export { destination } => {
            let documents = session.md_documents()?;
            export_tasks(&directory.join(destination), &documents).map_err(Error::Export)?;
            Ok(Output::Silent)
        }
    }
}

fn export_tasks(directory: &Path, documents: &[ExportDocument]) -> Result<(), ExportError> {
    let write_error = |path: &Path, source| ExportError {
        path: path.to_owned(),
        source,
    };
    fs::create_dir(directory).map_err(|source| write_error(directory, source))?;
    for document in documents {
        let path = directory.join(document.filename());
        File::create_new(&path)
            .and_then(|mut file| file.write_all(document.text().as_bytes()))
            .map_err(|source| write_error(&path, source))?;
    }
    Ok(())
}

fn edit(
    session: &mut GitSession,
    directory: &Path,
    task: TaskRef,
    editor: Option<PathBuf>,
) -> Result<Output, crate::Error> {
    let draft = session.md_draft(&task)?;
    let editor = trail_editor::Editor::select(editor).map_err(Error::SelectEditor)?;
    let (mut temporary, path) = create_draft(draft.text()).map_err(Error::Create)?;
    temporary.disable_cleanup(true);
    let retained = |source| {
        Error::Draft(DraftError {
            task: task.clone(),
            failure: DraftFailure::Retained {
                path: path.clone(),
                source,
            },
        })
    };
    editor
        .run(directory, &path)
        .map_err(|source| retained(source.into()))?;
    let edited = fs::read(&path).map_err(|source| {
        Error::Draft(DraftError {
            task: task.clone(),
            failure: DraftFailure::Read(ReadFailure {
                path: path.clone(),
                source,
            }),
        })
    })?;
    session
        .md_apply(draft, &edited)
        .map_err(|error| retained(RetainedFailure::Apply(Box::new(error))))?;
    temporary.disable_cleanup(false);
    Ok(Output::Silent)
}

fn create_draft(text: &str) -> io::Result<(TempDir, PathBuf)> {
    let temporary = tempfile::Builder::new()
        .prefix("trail-edit-")
        .permissions(Permissions::from_mode(0o700))
        .tempdir_in(path::absolute(env::temp_dir())?)?;
    let path = temporary.path().join("task.md");
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)?
        .write_all(text.as_bytes())?;
    Ok((temporary, path))
}
