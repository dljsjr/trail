//! Immutable snapshots of legacy Trail task data.

use std::path::{Path, PathBuf};

use trail_backend_gix::{Git, TREE_MODE};
use trail_object_id::ObjectId;
use trail_op::ImportPath;

mod failsafe;
mod layout;
mod project;
mod task;

pub use layout::{Family, MovedKey};
pub use project::{Project, ProjectMetadata};
pub use task::{DataError, LegacyKey, Participant, Task};

/// Files read together so their task and move keys are unique across the snapshot.
#[derive(Debug, PartialEq, Eq)]
pub struct Snapshot {
    commit: ObjectId,
    root: SourcePath,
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

    pub fn tasks(&self) -> impl Iterator<Item = &Task> {
        self.projects
            .iter()
            .flat_map(Project::families)
            .flat_map(Family::tasks)
    }

    pub fn projects(&self) -> &[Project] {
        &self.projects
    }

    pub fn moves(&self) -> &[MovedKey] {
        &self.moves
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourcePath(Option<ImportPath>);

impl SourcePath {
    pub fn as_str(&self) -> &str {
        self.0.as_ref().map_or(".", ImportPath::as_str)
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
        first: ImportPath,
        second: ImportPath,
    },
    #[error("Couldn't read legacy task data: {path}")]
    Data {
        path: ImportPath,
        #[source]
        source: DataError,
    },
}

pub fn read(source: &Path, commit: ObjectId, path: &Path) -> Result<Snapshot, Error> {
    let root = SourcePath::new(path)?;
    let repo = trail_repository::open_at(source)?;
    let git = Git::open(&repo, Default::default())?;
    let snapshot = git.commit_snapshot(commit)?;
    let tree = task_tree(&git, snapshot.tree, &root)?;
    let catalog = layout::scan(&git, tree, &root)?;
    let commit_time = jiff::Timestamp::from_second(snapshot.committer_seconds)
        .map_err(|source| Error::CommitTime { commit, source })?;
    Ok(Snapshot {
        commit,
        root,
        projects: catalog.projects,
        commit_time,
        moves: catalog.moves,
    })
}

impl SourcePath {
    fn item(path: ImportPath) -> Self {
        Self(Some(path))
    }

    fn join(&self, name: &ImportPath) -> ImportPath {
        self.0
            .as_ref()
            .map_or_else(|| name.clone(), |root| root.join(name))
    }

    fn new(path: &Path) -> Result<Self, Error> {
        match path.to_str() {
            Some(".") => Some(Self(None)),
            Some(text) => text.parse().ok().map(Self::item),
            None => None,
        }
        .ok_or_else(|| Error::InvalidPath(path.to_owned()))
    }
}

fn task_tree(git: &Git, mut tree: ObjectId, path: &SourcePath) -> Result<ObjectId, Error> {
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
