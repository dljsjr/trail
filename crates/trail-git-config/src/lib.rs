// SPDX-License-Identifier: AGPL-3.0-only

use trail_repo_check::Checked;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Durability {
    #[default]
    Full,
    Ordered,
    Off,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub identity: Option<String>,
    pub remote: Option<String>,
    pub durability: Durability,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot open Git repository at {path} to read configuration")]
    Open {
        path: std::path::PathBuf,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error("Git configuration value for {key} is not UTF-8")]
    ConfigEncoding {
        key: &'static str,
        #[source]
        source: std::string::FromUtf8Error,
    },
    #[error("invalid trail.durability value {0:?}; use full, ordered, or off")]
    Durability(String),
}

pub fn read(repo: &Checked) -> Result<Settings, Error> {
    let git_dir = &repo.location().git_dir;
    let repo = gix::open::Options::default()
        .open_path_as_is(true)
        .open(git_dir)
        .map_err(|source| Error::Open {
            path: git_dir.clone(),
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
    let durability = match setting("trail.durability")?.as_deref() {
        None | Some("full") => Durability::Full,
        Some("ordered") => Durability::Ordered,
        Some("off") => Durability::Off,
        Some(value) => return Err(Error::Durability(value.into())),
    };
    Ok(Settings {
        identity: setting("trail.identity")?,
        remote: setting("trail.remote")?,
        durability,
    })
}
