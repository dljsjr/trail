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
pub use task::{DataError, LegacyKey, Participant, Task};

/// Files read together so their task and move keys are unique across the snapshot.
#[derive(Debug, PartialEq, Eq)]
pub struct Snapshot {
    commit: ObjectId,
    root: SourcePath,
    tasks: Vec<Task>,
    projects: Vec<Project>,
    commit_time: jiff::Timestamp,
    moves: Vec<MovedKey>,
}

impl Snapshot {
    pub fn commit(&self) -> ObjectId {
        self.commit
    }

    pub fn root(&self) -> &SourcePath {
        &self.root
    }

    pub fn commit_time(&self) -> jiff::Timestamp {
        self.commit_time
    }

    pub fn tasks(&self) -> &[Task] {
        &self.tasks
    }

    pub fn projects(&self) -> &[Project] {
        &self.projects
    }

    pub fn moves(&self) -> &[MovedKey] {
        &self.moves
    }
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

pub fn read(source: &Path, commit: ObjectId, path: &Path) -> Result<Snapshot, Error> {
    let root = SourcePath::new(path)?;
    let repo = trail_repository::open_at(source)?;
    let git = Git::open(&repo, Default::default())?;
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
