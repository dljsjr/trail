// SPDX-License-Identifier: AGPL-3.0-only

mod configured_remote;

pub use configured_remote::ConfiguredRemote;

use std::{
    fmt,
    path::{Path, PathBuf},
};

use trail_fsync::{Durability, Syncer};
use trail_id::{EntityId, ParseIdError};
use trail_layout::RemoteName;
use trail_repository::{Checked, StoreRepository};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub durability: Durability,
    pub prune_expire_warning: Option<PruneExpireWarning>,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum PruneExpireWarning {
    #[error(
        "Git setting `gc.pruneExpire` is `{}`, which lets `git gc` delete new Trail data.",
        .0.escape_debug()
    )]
    UnderOneHour(String),
    #[error(
        "Git setting `gc.pruneExpire` has a value Trail doesn't understand: `{}`.",
        .0.escape_debug()
    )]
    Unreadable(String),
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Couldn't open the Git repository: {path}")]
    Open {
        path: PathBuf,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error("Git setting `{key}` isn't valid UTF-8")]
    ConfigEncoding {
        key: &'static str,
        #[source]
        source: std::string::FromUtf8Error,
    },
    #[error("Git setting `{key}` isn't a valid remote name")]
    RemoteName {
        key: &'static str,
        #[source]
        source: trail_layout::RemoteNameError,
    },
    #[error("Git setting `trail.remote` has been replaced by `trail.fetch` and `trail.push`")]
    ReplacedRemote(String),
    #[error("Git remote `{0}` isn't configured")]
    UnconfiguredRemote(RemoteName),
    #[error("Git setting `remote.{remote}.fetch` has an invalid refspec: `{}`", .refspec.escape_debug())]
    FetchRefspec {
        remote: RemoteName,
        refspec: String,
        #[source]
        source: gix::Error,
    },
    #[error("Git setting `remote.{remote}.fetch` maps a pushed Trail ref outside `{prefix}`: `{}`", .refspec.escape_debug())]
    PushTrackingRefspec {
        remote: RemoteName,
        prefix: String,
        refspec: String,
    },
    #[error("Git setting `trail.identity` isn't a valid identity ID")]
    Identity(#[from] ParseIdError),
    #[error(transparent)]
    Durability(#[from] trail_fsync::Error),
    #[error("Couldn't write the Git config file: {path}")]
    WriteIdentity {
        path: PathBuf,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
}

#[derive(Debug)]
pub struct User {
    pub name: Option<String>,
    pub email: Option<String>,
}

/// A repository's Git configuration, read once when this is opened.
pub struct GitConfig {
    repository: gix::Repository,
    working_dir: PathBuf,
}

impl GitConfig {
    pub fn open(repo: &Checked) -> Result<Self, Error> {
        Ok(Self::from_parts(repo, open_at(repo.git_dir())?))
    }

    pub fn from_store(opened: &StoreRepository<'_>) -> Self {
        Self::from_parts(opened.checked(), opened.repository().clone())
    }

    fn from_parts(repo: &Checked, repository: gix::Repository) -> Self {
        Self {
            repository,
            working_dir: repo.work_tree().unwrap_or(repo.git_dir()).to_owned(),
        }
    }

    pub fn user(&self) -> Result<User, Error> {
        let config = self.repository.config_snapshot();
        Ok(User {
            name: setting(&config, "user.name")?,
            email: setting(&config, "user.email")?,
        })
    }

    pub fn settings(&self) -> Result<Settings, Error> {
        let config = self.repository.config_snapshot();
        Ok(Settings {
            durability: setting(&config, "trail.durability")?
                .as_deref()
                .map(str::parse)
                .transpose()?
                .unwrap_or_default(),
            prune_expire_warning: config
                .string("gc.pruneExpire")
                .and_then(prune_expire_warning),
        })
    }

    /// Only a sync reads these, so that a bad value stops nothing else.
    pub fn sync_remotes(&self) -> Result<SyncRemotes, Error> {
        sync_remotes(&self.repository.config_snapshot())
    }

    pub fn remote(&self, name: &RemoteName) -> Result<ConfiguredRemote, Error> {
        configured_remote::remote(&self.repository, &self.working_dir, name)
    }
}

fn open_at(git_dir: &Path) -> Result<gix::Repository, Error> {
    gix::open::Options::default()
        .open_path_as_is(true)
        .open(git_dir)
        .map_err(|source| Error::Open {
            path: git_dir.to_owned(),
            source: Box::new(source),
        })
}

fn setting(config: &gix::config::Snapshot<'_>, key: &'static str) -> Result<Option<String>, Error> {
    config.string(key).map(|value| text(key, value)).transpose()
}

fn text(key: &'static str, value: gix::bstr::BString) -> Result<String, Error> {
    String::from_utf8(value.into()).map_err(|source| Error::ConfigEncoding { key, source })
}

/// The identity setting as it is now. Only a command that writes reads it, so
/// that a bad value stops nothing else, and it reads it under the lock,
/// because another command may have just set it.
pub fn identity(repo: &Checked) -> Result<Option<EntityId>, Error> {
    let repo = open_at(repo.git_dir())?;
    let config = repo.config_snapshot();
    Ok(setting(&config, "trail.identity")?
        .as_deref()
        .map(str::parse)
        .transpose()?)
}

/// Where a sync gets changes from and where it publishes them.
#[derive(Debug, PartialEq, Eq)]
pub struct SyncRemotes {
    /// The first value of `trail.fetch`, or `origin`.
    pub fetch: RemoteName,
    /// The further values of `trail.fetch`, in Git's order.
    pub also_fetch: Vec<RemoteName>,
    /// `trail.push`, or `origin`.
    pub push: RemoteName,
}

fn sync_remotes(config: &gix::config::Snapshot<'_>) -> Result<SyncRemotes, Error> {
    if let Some(value) = setting(config, "trail.remote")? {
        return Err(Error::ReplacedRemote(value));
    }
    let remote = |key: &'static str, value: &str| {
        value
            .parse::<RemoteName>()
            .map_err(|source| Error::RemoteName { key, source })
    };
    let mut fetched = config
        .plumbing()
        .strings("trail.fetch")
        .unwrap_or_default()
        .into_iter()
        .map(|value| {
            let value = text("trail.fetch", value)?;
            remote("trail.fetch", &value)
        });
    let fetch = match fetched.next() {
        Some(first) => first?,
        None => remote("trail.fetch", ORIGIN)?,
    };
    let also_fetch = fetched.collect::<Result<_, _>>()?;
    let push = setting(config, "trail.push")?;
    let push = remote("trail.push", push.as_deref().unwrap_or(ORIGIN))?;
    Ok(SyncRemotes {
        fetch,
        also_fetch,
        push,
    })
}

const ORIGIN: &str = "origin";

fn prune_expire_warning(value: gix::bstr::BString) -> Option<PruneExpireWarning> {
    let Ok(text) = std::str::from_utf8(&value) else {
        return Some(PruneExpireWarning::Unreadable(value.to_string()));
    };
    if text.eq_ignore_ascii_case("never") {
        return None;
    }
    if text.eq_ignore_ascii_case("all") {
        return Some(PruneExpireWarning::UnderOneHour(value.to_string()));
    }
    let now = gix::date::ZonedDateTime::now();
    let newest_safe_cutoff = now.timestamp().as_second() - 3600;
    match gix::date::parse(text, Some(now)) {
        Ok(cutoff) if cutoff.seconds <= newest_safe_cutoff => None,
        Ok(_) => Some(PruneExpireWarning::UnderOneHour(value.to_string())),
        Err(_) => Some(PruneExpireWarning::Unreadable(value.to_string())),
    }
}

pub fn set_identity(
    repo: &Checked,
    identity: EntityId,
    durability: Durability,
) -> Result<(), Error> {
    let dir = repo.common_dir();
    update_identity(dir, &identity.to_string(), &Syncer::new(durability)).map_err(|source| {
        Error::WriteIdentity {
            path: dir.join("config"),
            source,
        }
    })
}

#[derive(Debug)]
struct ConfigLockError(gix::Error);

impl fmt::Display for ConfigLockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for ConfigLockError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        // The lock's classification frame repeats the IO error's text.
        // The diagnostic iterator skips that frame.
        self.0.iter_errors().nth(1)
    }
}

fn update_identity(
    dir: &Path,
    identity: &str,
    syncer: &Syncer<'_>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let path = dir.join("config");
    let mut lock = gix::lock::File::acquire_to_update_resource(
        &path,
        gix::lock::acquire::Fail::Immediately,
        None,
        Default::default(),
    )
    .map_err(ConfigLockError)?;
    let mut config =
        gix::config::File::from_path_no_includes(path.clone(), gix::config::Source::Local)?;
    config.set_raw_value("trail.identity", identity)?;
    let permissions = path.metadata()?.permissions();
    lock.with_mut(|file| file.set_permissions(permissions))?;
    config.write_to(&mut lock)?;
    syncer.flush(lock.lock_path())?;
    syncer.rename(&path, || lock.commit())?;
    syncer.flush(dir)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, fs};

    use trail_fsync::{Event, Method};
    use trail_testkit::Fixture;

    use super::*;

    #[test]
    fn identity_config_flushes_the_lock_before_rename_then_flushes_its_directory() {
        let fixture = Fixture::new();
        let repo = fixture.git_repo("repo");
        let dir = repo.join(".git");
        let path = dir.join("config");
        let lock = dir.join("config.lock");
        #[cfg(target_os = "linux")]
        let flush = Method::Fsync;
        #[cfg(target_os = "macos")]
        let flush = Method::FullFsync;
        for (mode, method) in [(Durability::On, Some(flush)), (Durability::Off, None)] {
            fixture.git(&repo, &["config", "--local", "trail.identity", "old-id"]);
            let events = RefCell::new(Vec::new());
            let observe = |event: Event<'_>| {
                let event = match event {
                    Event::Sync {
                        path: synced,
                        method,
                    } => {
                        if synced == lock {
                            assert!(fs::read_to_string(&path).unwrap().contains("old-id"));
                            assert!(fs::read_to_string(&lock).unwrap().contains("new-id"));
                        }
                        (synced.to_owned(), Some(method))
                    }
                    Event::Renamed { destination } => {
                        assert!(!lock.exists());
                        assert!(fs::read_to_string(&path).unwrap().contains("new-id"));
                        (destination.to_owned(), None)
                    }
                };
                events.borrow_mut().push(event);
            };

            update_identity(&dir, "new-id", &Syncer::new(mode).with_observer(&observe)).unwrap();

            let mut expected = vec![(path.clone(), None)];
            if method.is_some() {
                expected.insert(0, (lock.clone(), method));
                expected.push((dir.clone(), method));
            }
            assert_eq!(events.into_inner(), expected, "{mode:?}");
        }
    }
}
