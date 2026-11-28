use std::fmt::Display;

use trail_backend_gix::Git;
use trail_config::MinKeyLength;
use trail_fsync::Durability;
use trail_git_config::PruneExpireWarning;
use trail_id::EntityId;
use trail_identity::Identity;
use trail_repo_check::Checked;
use trail_store::Store;

use crate::{Board, BoardRenderer, BoxError, Error, IdentityConfig};

pub type GitBoard<R> = Board<Git, GitClone, R>;

pub struct GitClone {
    checked: Checked,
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

impl<R: BoardRenderer> GitBoard<R> {
    pub fn open_git(
        checked: Checked,
        renderer: R,
        waiting: impl Fn(&dyn Display) + 'static,
    ) -> Result<(Self, Option<PruneExpireWarning>), Error> {
        let (backend, clone, warning) = git_components(checked)?;
        Ok((
            Self::open(Store::open(backend)?, clone, renderer, waiting),
            warning,
        ))
    }

    pub fn init_git(
        checked: Checked,
        minimum: MinKeyLength,
        renderer: R,
        waiting: impl Fn(&dyn Display) + 'static,
    ) -> Result<(Self, Option<PruneExpireWarning>), Error> {
        let (backend, clone, warning) = git_components(checked)?;
        Ok((
            Self::init(backend, clone, renderer, minimum, waiting)?,
            warning,
        ))
    }
}

fn git_components(checked: Checked) -> Result<(Git, GitClone, Option<PruneExpireWarning>), Error> {
    let settings = trail_git_config::read(&checked)?;
    let backend = Git::open(&checked, settings.durability)?;
    Ok((
        backend,
        GitClone {
            checked,
            durability: settings.durability,
        },
        settings.prune_expire_warning,
    ))
}
