// SPDX-License-Identifier: AGPL-3.0-only

use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Eq)]
pub struct Location {
    git_dir: PathBuf,
    common_dir: PathBuf,
    work_tree: Option<PathBuf>,
}

impl Location {
    pub fn git_dir(&self) -> &Path {
        &self.git_dir
    }

    pub fn common_dir(&self) -> &Path {
        &self.common_dir
    }

    pub fn work_tree(&self) -> Option<&Path> {
        self.work_tree.as_deref()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(
        "There is no Git repository in {0} or in any directory above it. Trail keeps its data in a Git repository. Run the command in a Git repository, or name one with `-C <directory>`."
    )]
    NotRepository(PathBuf),
    #[error("Trail cannot read the link to the Git directory: {path}")]
    GitLink {
        path: PathBuf,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error("Trail cannot access this path: {path}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

pub fn discover(start: &Path) -> Result<Location, Error> {
    let start = canonicalize(start)?;
    for dir in start.ancestors() {
        let dot_git = dir.join(".git");
        if let Some(metadata) = metadata(&dot_git)? {
            let git_dir = if metadata.is_dir() {
                dot_git
            } else {
                gix_discover::path::from_gitdir_file(&dot_git).map_err(|source| Error::GitLink {
                    path: dot_git,
                    source: Box::new(source),
                })?
            };
            return location(&git_dir, Some(dir.to_owned()));
        }
        if is_dir(&dir.join(".jj"))? {
            let repo = dir.join(".jj/repo");
            let repo = if is_dir(&repo)? {
                repo
            } else {
                required_link(&repo)?
            };
            let target = required_link(&repo.join("store/git_target"))?;
            return location(&target, Some(dir.to_owned()));
        }
        if dir.file_name().is_some_and(|name| name == ".git") {
            // The Git directory of a repository that has a working tree looks
            // like a bare repository; the parent's `.git` finds the tree.
            continue;
        }
        if metadata(&dir.join("HEAD"))?.is_some_and(|m| m.is_file())
            && is_dir(&dir.join("objects"))?
            && is_dir(&dir.join("refs"))?
        {
            return location(dir, None);
        }
    }
    Err(Error::NotRepository(start))
}

fn location(git_dir: &Path, work_tree: Option<PathBuf>) -> Result<Location, Error> {
    let git_dir = canonicalize(git_dir)?;
    let common_dir = match path_link(&git_dir.join("commondir"))? {
        Some(path) => canonicalize(&path)?,
        None => git_dir.clone(),
    };
    Ok(Location {
        git_dir,
        common_dir,
        work_tree,
    })
}

fn is_dir(path: &Path) -> Result<bool, Error> {
    Ok(metadata(path)?.is_some_and(|metadata| metadata.is_dir()))
}

fn metadata(path: &Path) -> Result<Option<std::fs::Metadata>, Error> {
    match path.metadata() {
        Ok(metadata) => Ok(Some(metadata)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(io_error(path, source)),
    }
}

fn path_link(path: &Path) -> Result<Option<PathBuf>, Error> {
    gix_discover::path::from_plain_file_relative_to_file(path)
        .transpose()
        .map_err(|source| io_error(path, source))
}

fn required_link(path: &Path) -> Result<PathBuf, Error> {
    path_link(path)?.ok_or_else(|| io_error(path, std::io::ErrorKind::NotFound.into()))
}

fn canonicalize(path: &Path) -> Result<PathBuf, Error> {
    path.canonicalize().map_err(|source| io_error(path, source))
}

fn io_error(path: &Path, source: std::io::Error) -> Error {
    Error::Io {
        path: path.to_owned(),
        source,
    }
}
