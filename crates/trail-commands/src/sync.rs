use std::{path::PathBuf, rc::Rc};

use trail_config::{ConfigMatch, PushPermit};
use trail_integration::SyncSource;
use trail_layout::{RemoteName, StoreRef};
use trail_op::EntityType;
use trail_store::{MergeAuthor, Store};

use crate::{Error, IdentityConfig, Session, TaskFiles, now};

#[derive(Debug)]
pub struct SyncReport {
    /// The remotes whose changes were brought in, in order.
    pub fetched: Vec<RemoteName>,
    pub joined: bool,
    pub integrated: usize,
    /// The remote that the sync published to, if it was asked to publish.
    pub pushed_to: Option<RemoteName>,
    pub pushed: usize,
}

pub struct Integrated {
    pub changed_refs: usize,
    /// Permission to push, when the destination lacks something.
    pub push: Option<PushPermit>,
}

impl<C: IdentityConfig, R: TaskFiles> Session<C, R> {
    /// Brings in each of `sources` in order, after comparing all of them and
    /// `destination` with this repository's data.
    pub fn integrate(
        &mut self,
        sources: &[SyncSource],
        destination: Option<&SyncSource>,
        index_path: PathBuf,
    ) -> Result<Integrated, Error> {
        let diagnostics = Rc::clone(&self.diagnostics);
        let (mut session, permit) = self.lock_with(|store, _| {
            for source in sources {
                compare(store, source)?;
            }
            destination
                .map(|destination| Ok::<_, Error>((destination, compare(store, destination)?)))
                .transpose()
        })?;
        let changed_refs = trail_integration::integrate(
            &session.lock,
            sources,
            session.schema,
            index_path,
            move |error| diagnostics.warn(error),
            session.observer,
            || merge_author(session.config),
        )?;
        let store = session.store;
        session.finish()?;
        let push = match permit {
            Some((destination, (permit, empty))) => {
                let mut lacks = empty;
                for ty in EntityType::ALL {
                    let name = StoreRef::Entity(ty);
                    lacks |= store.tip(name)? != destination.tracking.tip(name);
                }
                lacks.then_some(permit)
            }
            None => None,
        };
        Ok(Integrated { changed_refs, push })
    }
}

/// Who signs the commits that combine changes.
fn merge_author(config: &impl IdentityConfig) -> Result<MergeAuthor, Error> {
    let git = config.user().map_err(Error::IdentityConfig)?;
    Ok(MergeAuthor {
        name: git.name().to_owned(),
        email: git.email().to_owned(),
        seconds: now()?.seconds(),
    })
}

/// The permission to push to a source that holds this repository's data or
/// none, and whether it holds none.
fn compare(store: &Store, source: &SyncSource) -> Result<(PushPermit, bool), Error> {
    match store.compare_config(&source.remote, &source.tracking)? {
        ConfigMatch::Same(permit) => Ok((permit, false)),
        ConfigMatch::Empty(permit) => Ok((permit, true)),
        ConfigMatch::Join(_) | ConfigMatch::NoStore => {
            // Another tool removed the config after this session was opened.
            Err(trail_store::Error::MissingConfig.into())
        }
    }
}
