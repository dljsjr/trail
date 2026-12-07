use std::{path::PathBuf, rc::Rc};

use trail_config::PushPermit;
use trail_integration::SyncSource;
use trail_layout::RemoteName;
use trail_store::MergeAuthor;
use trail_views::PinnedState;

use crate::{Error, IdentityConfig, Session, TaskFiles, now, write::write_files};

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
    /// `destination` with this repository's data. `joined` marks an adoption
    /// that took place before this session opened.
    pub fn integrate(
        &mut self,
        sources: &[SyncSource],
        destination: Option<&SyncSource>,
        index_path: PathBuf,
        joined: bool,
    ) -> Result<Integrated, Error> {
        let diagnostics = Rc::clone(&self.diagnostics);
        let (session, permit) = self.lock_with(|store, _| {
            for source in sources {
                store.compare_config(&source.remote, source.tracking)?;
            }
            destination
                .map(|destination| {
                    let permit = store.compare_config(&destination.remote, destination.tracking)?;
                    Ok::<_, Error>((destination.tracking, permit))
                })
                .transpose()
        })?;
        let changed_refs = trail_integration::integrate(
            &session.lock,
            sources,
            session.schema,
            index_path,
            {
                let diagnostics = Rc::clone(&diagnostics);
                move |error| diagnostics.warn(error)
            },
            session.observer,
            || merge_author(session.config),
        )?;
        let store = session.store;
        drop(session.state);
        let pinned = PinnedState::read(store.head()?, session.schema)?;
        write_files(session.task_files, &pinned.state().view(session.schema)?)?;
        let push = match permit {
            Some((tracking, permit)) => (Some(store.tip()?) != tracking).then_some(permit),
            None => None,
        };
        if joined || changed_refs != 0 {
            pinned.save_lookup_index(session.schema, |warning| {
                diagnostics.warn(warning);
            });
        }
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
