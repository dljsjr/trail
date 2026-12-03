use std::{error::Error as StdError, fmt::Display, path::PathBuf, sync::Arc};

mod sync;
pub use sync::sync;

use trail_commands::{BoardRenderer, IdentityConfig, Session};

use trail_backend_gix::Git;
use trail_config::MinKeyLength;
use trail_fsync::Durability;
use trail_git_config::PruneExpireWarning;
use trail_id::EntityId;
use trail_identity::Identity;
use trail_opindex::{Recorder, SaveError};
use trail_repo_check::Checked;
use trail_store::Store;

type BoxError = Box<dyn StdError + Send + Sync>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    GitConfig(#[from] trail_git_config::Error),
    #[error(transparent)]
    Transport(#[from] trail_transport::Error),
    #[error("Git setting `trail.remote` isn't a valid remote name")]
    RemoteName(#[source] trail_layout::RemoteNameError),
    #[error("Git remote `{remote}` didn't accept all Trail changes")]
    PushRejected {
        remote: trail_layout::RemoteName,
        report: trail_transport::PushReport,
    },
    #[error(transparent)]
    Backend(#[from] trail_backend_gix::Error),
    #[error(transparent)]
    Store(#[from] trail_store::Error),
    #[error(transparent)]
    Session(#[from] trail_commands::Error),
}

pub type GitSession<R> = Session<Git, GitClone, R>;

pub struct GitClone {
    checked: Arc<Checked>,
    durability: Durability,
}

impl IdentityConfig for GitClone {
    fn identity(&self) -> Result<Option<EntityId>, BoxError> {
        Ok(trail_git_config::identity(&self.checked)?)
    }

    fn user(&self) -> Result<Identity, BoxError> {
        let user = trail_git_config::user(&self.checked)?;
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

/// `unsaved` hears of the operation index if a write can't record itself in it.
pub fn open<R: BoardRenderer>(
    checked: Checked,
    renderer: R,
    waiting: impl Fn(&dyn Display) + 'static,
    unsaved: impl Fn(&SaveError) + 'static,
) -> Result<(GitSession<R>, Option<PruneExpireWarning>), Error> {
    let recorder = recorder(&checked, unsaved);
    let (backend, clone, warning) = git_components(checked)?;
    let session = Session::open(Store::open(backend)?, clone, renderer, waiting);
    Ok((session.observing(recorder), warning))
}

pub fn init<R: BoardRenderer>(
    checked: Checked,
    minimum: MinKeyLength,
    renderer: R,
    waiting: impl Fn(&dyn Display) + 'static,
    unsaved: impl Fn(&SaveError) + 'static,
) -> Result<(GitSession<R>, Option<PruneExpireWarning>), Error> {
    let recorder = recorder(&checked, unsaved);
    let (backend, clone, warning) = git_components(checked)?;
    let session = Session::init(backend, clone, renderer, minimum, waiting)?;
    Ok((session.observing(recorder), warning))
}

fn recorder(checked: &Checked, unsaved: impl Fn(&SaveError) + 'static) -> Box<Recorder> {
    Box::new(Recorder::new(index_path(checked), unsaved))
}

fn index_path(checked: &Checked) -> PathBuf {
    checked.location().common_dir().join("trail/opindex")
}

fn git_components(checked: Checked) -> Result<(Git, GitClone, Option<PruneExpireWarning>), Error> {
    let settings = trail_git_config::read(&checked)?;
    let backend = Git::open(&checked, settings.durability)?;
    Ok((
        backend,
        GitClone {
            checked: Arc::new(checked),
            durability: settings.durability,
        },
        settings.prune_expire_warning,
    ))
}
