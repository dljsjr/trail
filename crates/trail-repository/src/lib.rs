// SPDX-License-Identifier: AGPL-3.0-only

use std::{
    env,
    path::{Path, PathBuf},
};

use gix::sec::Trust;
use gix_discover::{repository, upwards};

/// A repository that Trail can use.
#[derive(Debug, PartialEq, Eq)]
pub struct Checked {
    git_dir: PathBuf,
    common_dir: PathBuf,
    work_tree: Option<PathBuf>,
}

impl Checked {
    pub fn git_dir(&self) -> &Path {
        &self.git_dir
    }

    pub fn common_dir(&self) -> &Path {
        &self.common_dir
    }

    pub fn work_tree(&self) -> Option<&Path> {
        self.work_tree.as_deref()
    }

    fn root(&self) -> &Path {
        self.work_tree().unwrap_or(self.git_dir())
    }

    pub fn open_store(&self) -> Result<StoreRepository<'_>, Error> {
        let path = self.git_dir();
        let repository = gix::open::Options::default()
            .config_overrides(["core.useReplaceRefs=false"])
            .open_path_as_is(true)
            .open(path)
            .map_err(|source| Error::Open {
                path: path.to_owned(),
                source: Box::new(source),
            })?;
        Ok(StoreRepository {
            checked: self,
            repository,
        })
    }
}

/// One opening of the repository, with Git replacement refs disabled.
pub struct StoreRepository<'a> {
    checked: &'a Checked,
    repository: gix::Repository,
}

impl StoreRepository<'_> {
    pub fn checked(&self) -> &Checked {
        self.checked
    }

    pub fn repository(&self) -> &gix::Repository {
        &self.repository
    }

    pub fn into_repository(self) -> gix::Repository {
        self.repository
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Not in a Git repository: {0}")]
    NotRepository(PathBuf),
    #[error("The `.git` file doesn't lead to a Git repository: {0}")]
    BrokenGitFile(PathBuf),
    #[error("`GIT_DIR` doesn't name a Git repository: {path}")]
    GitDir {
        path: PathBuf,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error("Couldn't look for a Git repository from {path}")]
    Search {
        path: PathBuf,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error("Trail can't use a repository that another user owns: {path}")]
    Untrusted {
        path: PathBuf,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error("Couldn't open the Git repository: {path}")]
    Open {
        path: PathBuf,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error("Couldn't access {path}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("The repository at {0} uses reftable refs, which Trail doesn't support")]
    Reftable(PathBuf),
    #[error(
        "The repository at {path} uses the {format} object format, which Trail doesn't support"
    )]
    ObjectFormat { path: PathBuf, format: String },
    #[error("Couldn't read the Git config file: {path}")]
    Config {
        path: PathBuf,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
}

/// The repository that a command run in `directory` works on: the one that
/// `GIT_DIR` names, or the nearest one at or above `directory`.
pub fn open(directory: &Path) -> Result<Checked, Error> {
    let start = canonicalize(directory)?;
    match env::var_os("GIT_DIR") {
        Some(git_dir) => named(&start, &start.join(git_dir)),
        None => search(&start),
    }
}

/// Finds the repository at a separately named path, not the command's
/// `GIT_DIR` or `GIT_WORK_TREE`.
pub fn open_at(directory: &Path) -> Result<Checked, Error> {
    search(&canonicalize(directory)?)
}

/// The repository that the user names. As Git does, Trail takes it without a
/// search and without asking who owns it.
fn named(start: &Path, git_dir: &Path) -> Result<Checked, Error> {
    let kind = gix_discover::is_git(git_dir).map_err(|source| Error::GitDir {
        path: git_dir.to_owned(),
        source: Box::new(source),
    })?;
    let work_tree = match env::var_os("GIT_WORK_TREE") {
        Some(work_tree) => Some(start.join(work_tree)),
        None => repository::Path::from_dot_git_dir(git_dir.to_owned(), kind, start)
            .and_then(|path| path.into_repository_and_work_tree_directories().1),
    };
    let work_tree = work_tree.as_deref().map(canonicalize).transpose()?;
    check_format(location(git_dir, work_tree)?)
}

/// Searches upwards as Git does, within `GIT_CEILING_DIRECTORIES`. A jj
/// workspace, which Git doesn't know, hides what lies above it.
fn search(start: &Path) -> Result<Checked, Error> {
    let options = upwards::Options {
        match_ceiling_dir_or_error: false,
        cross_fs: true,
        ..Default::default()
    }
    .apply_environment();
    let ceilings = options.ceiling_dirs.clone();
    let found = match gix_discover::upwards_opts(start, options) {
        Ok((path, trust)) => {
            let (git_dir, work_tree) = path.into_repository_and_work_tree_directories();
            let work_tree = work_tree.as_deref().map(canonicalize).transpose()?;
            Some((location(&git_dir, work_tree)?, trust))
        }
        Err(error) if found_nothing(&error) => None,
        Err(source) => {
            return Err(Error::Search {
                path: start.to_owned(),
                source: Box::new(source),
            });
        }
    };
    // gix searches a ceiling directory itself, which Git doesn't unless the
    // search starts there.
    let is_ceiling = |directory: &Path| {
        directory != start && ceilings.iter().any(|ceiling| ceiling == directory)
    };
    let visible = found.filter(|(repository, _)| !is_ceiling(repository.root()));
    let git_root = visible
        .as_ref()
        .map(|(repository, _)| repository.root())
        .filter(|root| start.starts_with(root));
    let workspace = jj_workspace(start, git_root)?;
    let found = visible.filter(|(repository, _)| {
        workspace.is_none_or(|workspace| repository.root().starts_with(workspace))
    });
    let end = match (&found, workspace) {
        (Some((repository, _)), _) => Some(repository.root()),
        (None, workspace) => workspace.and_then(Path::parent),
    };
    refuse_broken_git_file(start, |directory| {
        Some(directory) == end || is_ceiling(directory)
    })?;
    match (found, workspace) {
        (Some((repository, trust)), _) => admit(repository, trust),
        (None, Some(workspace)) => jj_repository(workspace),
        (None, None) => Err(Error::NotRepository(start.to_owned())),
    }
}

/// Git stops at a `.git` file that leads nowhere. gix searches on past it, so
/// any such file below where the search ended is one that it passed.
fn refuse_broken_git_file(start: &Path, ends_at: impl Fn(&Path) -> bool) -> Result<(), Error> {
    for directory in start
        .ancestors()
        .take_while(|directory| !ends_at(directory))
    {
        let link = directory.join(".git");
        if metadata(&link)?.is_some_and(|metadata| metadata.is_file()) {
            return Err(Error::BrokenGitFile(link));
        }
    }
    Ok(())
}

fn found_nothing(error: &gix::Error) -> bool {
    matches!(
        error.downcast_any_ref::<upwards::Error>(),
        Some(
            upwards::Error::NoGitRepository { .. }
                | upwards::Error::NoGitRepositoryWithinCeiling { .. }
                | upwards::Error::NoGitRepositoryWithinFs { .. }
        )
    )
}

fn jj_workspace<'a>(start: &'a Path, before: Option<&Path>) -> Result<Option<&'a Path>, Error> {
    for directory in start
        .ancestors()
        .take_while(|directory| Some(*directory) != before)
    {
        if is_dir(&directory.join(".jj"))? {
            return Ok(Some(directory));
        }
    }
    Ok(None)
}

/// The Git repository behind a jj workspace that has none of its own.
fn jj_repository(workspace: &Path) -> Result<Checked, Error> {
    let repo = workspace.join(".jj/repo");
    let repo = if is_dir(&repo)? {
        repo
    } else {
        required_link(&repo)?
    };
    let target = required_link(&repo.join("store/git_target"))?;
    let found = location(&target, Some(workspace.to_owned()))?;
    let trust = repository::trust(
        found.git_dir(),
        found.work_tree(),
        workspace,
        (found.git_dir(), None),
    )
    .map_err(|source| Error::Open {
        path: found.git_dir().to_owned(),
        source: Box::new(source),
    })?;
    admit(found, trust)
}

/// Refuses a repository that Trail found and can't use. `trust` says whether
/// the current user owns it.
fn admit(repository: Checked, trust: Trust) -> Result<Checked, Error> {
    let repository = check_format(repository)?;
    if trust < Trust::Full {
        require_safe_directory(&repository, trust)?;
    }
    Ok(repository)
}

/// Git's rule for a repository that another user owns: it is used only if the
/// Git setting `safe.directory` lists it. gix applies the rule when it opens one.
fn require_safe_directory(repository: &Checked, trust: Trust) -> Result<(), Error> {
    let opened = gix::open::Options::default()
        .with_trust(trust)
        .bail_if_untrusted(true)
        .open_path_as_is(true)
        .open(repository.git_dir());
    let Err(source) = opened else {
        return Ok(());
    };
    let path = repository
        .work_tree()
        .unwrap_or(repository.git_dir())
        .to_owned();
    Err(if source.is_permission_denied() {
        Error::Untrusted {
            path,
            source: Box::new(source),
        }
    } else {
        Error::Open {
            path,
            source: Box::new(source),
        }
    })
}

fn check_format(repository: Checked) -> Result<Checked, Error> {
    let path = repository.common_dir().join("config");
    // Inspect the format before gix tries to interpret the object store or refs.
    let config = gix::config::File::from_path_no_includes(path.clone(), gix::config::Source::Local)
        .map_err(|source| Error::Config {
            path,
            source: Box::new(source),
        })?;
    if config
        .string("extensions.refStorage")
        .is_some_and(|value| value.eq_ignore_ascii_case(b"reftable"))
    {
        return Err(Error::Reftable(repository.common_dir().to_owned()));
    }
    if let Some(format) = config.string("extensions.objectFormat")
        && format.as_slice() != b"sha1"
    {
        return Err(Error::ObjectFormat {
            path: repository.common_dir().to_owned(),
            format: format.to_string(),
        });
    }
    Ok(repository)
}

fn location(git_dir: &Path, work_tree: Option<PathBuf>) -> Result<Checked, Error> {
    let git_dir = canonicalize(git_dir)?;
    let common_dir = match path_link(&git_dir.join("commondir"))? {
        Some(path) => canonicalize(&path)?,
        None => git_dir.clone(),
    };
    Ok(Checked {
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

/// No test can give a directory to another user, so these hand
/// `require_safe_directory` the trust that discovery reports for one.
#[cfg(test)]
mod tests {
    use trail_testkit::Fixture;

    use super::*;

    const REPOSITORY: &str = "TRAIL_TEST_FOREIGN_REPOSITORY";
    const LISTED: &str = "TRAIL_TEST_LISTED";

    #[test]
    fn a_repository_that_another_user_owns_needs_a_safe_directory_entry() {
        if let Some(directory) = env::var_os(REPOSITORY) {
            let repository = open(Path::new(&directory)).unwrap();
            let result = require_safe_directory(&repository, Trust::Reduced);
            if env::var_os(LISTED).is_some() {
                result.unwrap();
            } else {
                assert!(
                    matches!(&result, Err(Error::Untrusted { path, .. }) if Some(path.as_path()) == repository.work_tree()),
                    "{result:?}"
                );
            }
            return;
        }
        let fixture = Fixture::new();
        let directory = fixture.git_repo("repo");
        let child = |listed: bool| {
            let mut command = fixture.command(env::current_exe().unwrap(), &directory);
            command
                .args([
                    "--exact",
                    "tests::a_repository_that_another_user_owns_needs_a_safe_directory_entry",
                ])
                .env(REPOSITORY, &directory);
            if listed {
                command.env(LISTED, "1");
            }
            let output = command.output().unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
            assert!(
                output.status.success() && stdout.contains("1 passed"),
                "{stdout}"
            );
        };

        child(false);
        fixture.git(
            &directory,
            &[
                "config",
                "--global",
                "--add",
                "safe.directory",
                directory.to_str().unwrap(),
            ],
        );
        child(true);
    }
}
