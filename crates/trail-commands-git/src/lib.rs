use std::{error::Error as StdError, path::PathBuf, rc::Rc, sync::Arc};

mod sync;
pub use sync::sync;

use trail_commands::{Diagnostics, IdentityConfig, Session};

use trail_backend_gix::Git;
use trail_fsync::Durability;
use trail_git_config::{GitConfig, Settings};
use trail_id::EntityId;
use trail_identity::Identity;
use trail_opindex::Recorder;
use trail_recovery::{Recover, Recovery};
use trail_repository::Checked;
use trail_schema::Schema;
use trail_store::Store;

type BoxError = Box<dyn StdError + Send + Sync>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    GitConfig(#[from] trail_git_config::Error),
    #[error(transparent)]
    Transport(#[from] trail_transport::Error),
    #[error("Git remote `{remote}` didn't accept the Trail changes")]
    PushRejected {
        remote: trail_layout::RemoteName,
        kind: trail_transport::Rejection,
        reason: String,
        destination: Option<String>,
        stderr: Vec<u8>,
    },
    #[error(transparent)]
    Backend(#[from] trail_backend_gix::Error),
    #[error(transparent)]
    Store(#[from] trail_store::Error),
    #[error(transparent)]
    Session(#[from] trail_commands::Error),
}

impl Recover for Error {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::Transport(error) => error.recovery(),
            Self::Backend(error) => error.recovery(),
            Self::Store(error) => error.recovery(),
            Self::Session(error) => error.recovery(),
            Self::GitConfig(_) | Self::PushRejected { .. } => None,
        }
    }
}

pub type GitSession = Session<GitClone>;

pub struct GitClone {
    checked: Checked,
    config: Rc<GitConfig>,
    durability: Durability,
}

impl IdentityConfig for GitClone {
    fn identity(&self) -> Result<Option<EntityId>, BoxError> {
        Ok(trail_git_config::identity(&self.checked)?)
    }

    fn user(&self) -> Result<Identity, BoxError> {
        let user = self.config.user()?;
        Ok(Identity::from_git_user(user.name, user.email)?)
    }

    fn set_identity(&self, identity: EntityId) -> Result<(), BoxError> {
        Ok(trail_git_config::set_identity(
            &self.checked,
            identity,
            self.durability,
        )?)
    }
}

pub fn open(
    checked: Checked,
    diagnostics: Rc<dyn Diagnostics>,
    schema: Arc<Schema>,
) -> Result<GitSession, Error> {
    let recorder = recorder(&checked, &diagnostics);
    let (backend, clone) = git_components(checked, diagnostics.as_ref())?;
    let session = Session::open(Store::open(backend)?, clone, diagnostics, schema);
    Ok(session.observing(recorder))
}

pub fn init(
    checked: Checked,
    diagnostics: Rc<dyn Diagnostics>,
    schema: Arc<Schema>,
) -> Result<GitSession, Error> {
    let recorder = recorder(&checked, &diagnostics);
    let (backend, clone) = git_components(checked, diagnostics.as_ref())?;
    Ok(Session::init(
        backend,
        clone,
        diagnostics,
        schema,
        recorder,
    )?)
}

fn recorder(checked: &Checked, diagnostics: &Rc<dyn Diagnostics>) -> Box<Recorder> {
    let diagnostics = Rc::clone(diagnostics);
    Box::new(Recorder::new(index_path(checked), move |error| {
        diagnostics.warn(error)
    }))
}

fn index_path(checked: &Checked) -> PathBuf {
    checked.common_dir().join("trail/opindex")
}

fn git_components(
    checked: Checked,
    diagnostics: &dyn Diagnostics,
) -> Result<(Git, GitClone), Error> {
    let opened = checked
        .open_store()
        .map_err(trail_backend_gix::Error::from)?;
    let config = GitConfig::from_store(&opened);
    let settings = read_settings(&config, diagnostics)?;
    let backend = Git::from_store(opened, settings.durability);
    Ok((
        backend,
        GitClone {
            checked,
            config: Rc::new(config),
            durability: settings.durability,
        },
    ))
}

fn read_settings(config: &GitConfig, diagnostics: &dyn Diagnostics) -> Result<Settings, Error> {
    let settings = config.settings()?;
    if let Some(warning) = &settings.prune_expire_warning {
        diagnostics.warn(warning);
    }
    Ok(settings)
}
