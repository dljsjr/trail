// SPDX-License-Identifier: AGPL-3.0-only

use std::path::{Path, PathBuf};

use trail_fsync::{Durability, Syncer};
use trail_id::{EntityId, ParseIdError};
use trail_repo_check::Checked;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub identity: Option<EntityId>,
    pub remote: Option<String>,
    pub durability: Durability,
    pub prune_expire_warning: Option<PruneExpireWarning>,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum PruneExpireWarning {
    #[error(
        "The Git setting gc.pruneExpire is {0:?}. Git can delete new Trail data before Trail finishes saving it. Set gc.pruneExpire to \"never\" or to one hour or more."
    )]
    UnderOneHour(String),
    #[error(
        "Trail cannot read the Git setting gc.pruneExpire, which is {0:?}. Set gc.pruneExpire to \"never\" or to one hour or more, so that Git does not delete new Trail data."
    )]
    Unreadable(String),
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Trail cannot open the Git repository to read its configuration: {path}")]
    Open {
        path: PathBuf,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error("The Git setting {key} is not valid UTF-8 text.")]
    ConfigEncoding {
        key: &'static str,
        #[source]
        source: std::string::FromUtf8Error,
    },
    #[error(
        "The Git setting trail.identity is not a valid identity ID. Set it to the ID of a Trail identity."
    )]
    Identity(#[from] ParseIdError),
    #[error(transparent)]
    Durability(#[from] trail_fsync::Error),
    #[error("Trail cannot save the Git setting trail.identity in this file: {path}")]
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

pub fn user(repo: &Checked) -> Result<User, Error> {
    let repo = open(repo)?;
    let config = repo.config_snapshot();
    Ok(User {
        name: setting(&config, "user.name")?,
        email: setting(&config, "user.email")?,
    })
}

fn open(repo: &Checked) -> Result<gix::Repository, Error> {
    let git_dir = repo.location().git_dir();
    gix::open::Options::default()
        .open_path_as_is(true)
        .open(git_dir)
        .map_err(|source| Error::Open {
            path: git_dir.to_owned(),
            source: Box::new(source),
        })
}

fn setting(config: &gix::config::Snapshot<'_>, key: &'static str) -> Result<Option<String>, Error> {
    config
        .string(key)
        .map(|value| {
            String::from_utf8(value.into()).map_err(|source| Error::ConfigEncoding { key, source })
        })
        .transpose()
}

pub fn identity(repo: &Checked) -> Result<Option<EntityId>, Error> {
    let repo = open(repo)?;
    configured_identity(&repo.config_snapshot())
}

fn configured_identity(config: &gix::config::Snapshot<'_>) -> Result<Option<EntityId>, Error> {
    Ok(setting(config, "trail.identity")?
        .as_deref()
        .map(str::parse)
        .transpose()?)
}

pub fn read(repo: &Checked) -> Result<Settings, Error> {
    let repo = open(repo)?;
    let config = repo.config_snapshot();
    Ok(Settings {
        identity: configured_identity(&config)?,
        remote: setting(&config, "trail.remote")?,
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
    let dir = repo.location().common_dir();
    update_identity(dir, &identity.to_string(), &Syncer::new(durability)).map_err(|source| {
        Error::WriteIdentity {
            path: dir.join("config"),
            source,
        }
    })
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
    )?;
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
        let modes = [
            (Durability::Full, Some(Method::Fsync)),
            (Durability::Ordered, Some(Method::Fsync)),
        ];
        #[cfg(target_os = "macos")]
        let modes = [
            (Durability::Full, Some(Method::FullFsync)),
            (Durability::Ordered, Some(Method::BarrierFsync)),
        ];
        for (mode, method) in modes.into_iter().chain([(Durability::Off, None)]) {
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
