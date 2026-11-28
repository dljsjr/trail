// SPDX-License-Identifier: AGPL-3.0-only

use std::path::{Path, PathBuf};

use trail_repo_check::Checked;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub identity: Option<String>,
    pub remote: Option<String>,
    pub prune_expire_warning: Option<PruneExpireWarning>,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum PruneExpireWarning {
    #[error("gc.pruneExpire = {0:?} allows Git to prune objects less than an hour old")]
    UnderOneHour(String),
    #[error("cannot interpret gc.pruneExpire = {0:?}; use never or at least one hour")]
    Unreadable(String),
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot open Git repository at {path} to read configuration")]
    Open {
        path: PathBuf,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error("Git configuration value for {key} is not UTF-8")]
    ConfigEncoding {
        key: &'static str,
        #[source]
        source: std::string::FromUtf8Error,
    },
    #[error("cannot write trail.identity to {path}")]
    WriteIdentity {
        path: PathBuf,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
}

pub fn read(repo: &Checked) -> Result<Settings, Error> {
    let git_dir = repo.location().git_dir();
    let repo = gix::open::Options::default()
        .open_path_as_is(true)
        .open(git_dir)
        .map_err(|source| Error::Open {
            path: git_dir.to_owned(),
            source: Box::new(source),
        })?;
    let config = repo.config_snapshot();
    let setting = |key: &'static str| {
        config
            .string(key)
            .map(|value| {
                String::from_utf8(value.into())
                    .map_err(|source| Error::ConfigEncoding { key, source })
            })
            .transpose()
    };
    Ok(Settings {
        identity: setting("trail.identity")?,
        remote: setting("trail.remote")?,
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

pub fn set_identity(repo: &Checked, identity: &str) -> Result<(), Error> {
    let path = repo.location().common_dir().join("config");
    update_identity(&path, identity).map_err(|source| Error::WriteIdentity { path, source })
}

fn update_identity(
    path: &Path,
    identity: &str,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut lock = gix::lock::File::acquire_to_update_resource(
        path,
        gix::lock::acquire::Fail::Immediately,
        None,
        Default::default(),
    )?;
    let mut config =
        gix::config::File::from_path_no_includes(path.to_owned(), gix::config::Source::Local)?;
    config.set_raw_value("trail.identity", identity)?;
    let permissions = path.metadata()?.permissions();
    lock.with_mut(|file| file.set_permissions(permissions))?;
    config.write_to(&mut lock)?;
    lock.commit()?;
    Ok(())
}
