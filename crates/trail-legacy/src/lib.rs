//! Immutable snapshots of legacy Trail task data.

use std::path::{Path, PathBuf};

use trail_backend_gix::{Git, TREE_MODE};
use trail_object_id::ObjectId;

mod failsafe;
mod layout;
mod project;
mod task;

pub use layout::MovedKey;
pub use project::{Project, ProjectMetadata};
pub use task::{DataError, LegacyKey, Task};

pub enum Selection<'a> {
    Explicit { commit: ObjectId, path: &'a Path },
}

#[derive(Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub commit: ObjectId,
    pub root: SourcePath,
    pub tasks: Vec<Task>,
    pub projects: Vec<Project>,
    pub commit_time: jiff::Timestamp,
    pub moves: Vec<MovedKey>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourcePath(String);

impl SourcePath {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for SourcePath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Repository(#[from] trail_repository::Error),
    #[error(transparent)]
    Git(#[from] trail_backend_gix::Error),
    #[error("The source commit doesn't hold a task directory: {0}")]
    MissingPath(PathBuf),
    #[error("The source path must be `.` or a path relative to the source commit: {0:?}")]
    InvalidPath(PathBuf),
    #[error("The legacy source commit {commit} has an invalid timestamp")]
    CommitTime {
        commit: ObjectId,
        #[source]
        source: jiff::Error,
    },
    #[error("Unsupported legacy task file or directory: {0}")]
    Layout(SourcePath),
    #[error("Two legacy task files use the same key: {first} and {second}")]
    Duplicate {
        first: SourcePath,
        second: SourcePath,
    },
    #[error("Couldn't read legacy task data: {path}")]
    Data {
        path: SourcePath,
        #[source]
        source: DataError,
    },
}

pub fn read(source: &Path, selection: Selection<'_>) -> Result<Snapshot, Error> {
    let Selection::Explicit { commit, path } = selection;
    let root = SourcePath::new(path)?;
    let repo = trail_repository::open(source)?;
    let git = Git::open_immutable(&repo)?;
    let tree = task_tree(&git, commit, &root)?;
    let catalog = layout::scan(&git, tree, &root)?;
    let commit_time = jiff::Timestamp::from_second(git.commit_time(commit)?)
        .map_err(|source| Error::CommitTime { commit, source })?;
    Ok(Snapshot {
        commit,
        root,
        tasks: catalog.tasks,
        projects: catalog.projects,
        commit_time,
        moves: catalog.moves,
    })
}

impl SourcePath {
    fn join(&self, name: &str) -> Self {
        if self.as_str() == "." {
            Self(name.to_owned())
        } else {
            Self(format!("{self}/{name}"))
        }
    }

    fn new(path: &Path) -> Result<Self, Error> {
        let text = path
            .to_str()
            .filter(|text| {
                *text == "."
                    || text.split('/').all(|part| {
                        !matches!(part, "" | "." | "..") && !part.chars().any(char::is_control)
                    })
            })
            .ok_or_else(|| Error::InvalidPath(path.to_owned()))?;
        Ok(Self(text.to_owned()))
    }
}

fn task_tree(git: &Git, commit: ObjectId, path: &SourcePath) -> Result<ObjectId, Error> {
    let mut tree = git.commit(commit)?.tree;
    if path.as_str() != "." {
        for part in path.as_str().split('/') {
            tree = git
                .tree(tree)?
                .into_iter()
                .find(|entry| entry.mode == TREE_MODE && entry.name == part.as_bytes())
                .ok_or_else(|| Error::MissingPath(path.as_str().into()))?
                .id;
        }
    }
    Ok(tree)
}
