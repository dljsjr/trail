use std::{path::PathBuf, rc::Rc};

use trail_config::PushPermit;
use trail_integration::SyncSource;
use trail_layout::RemoteName;
use trail_op::EntityType;
use trail_schema::Schema;
use trail_store::{MergeAuthor, Snapshot, StoredLog};
use trail_views::PinnedState;

use crate::{Error, IdentityConfig, Session, now};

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

impl<C: IdentityConfig> Session<C> {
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
        let diagnostics = &self.diagnostics;
        let store = &self.store;
        let schema = &self.schema;
        let lock = store.lock(|message| diagnostics.progress(message))?;
        for source in sources {
            store.compare_config(&source.remote, source.tracking)?;
        }
        let permit = destination
            .map(|destination| {
                let permit = store.compare_config(&destination.remote, destination.tracking)?;
                Ok::<_, Error>((destination.tracking, permit))
            })
            .transpose()?;
        check_local_history(&store.snapshot()?, schema)?;
        let changed_refs = trail_integration::integrate(
            &lock,
            sources,
            schema,
            index_path,
            {
                let diagnostics = Rc::clone(diagnostics);
                move |error| diagnostics.warn(error)
            },
            self.observer.as_mut(),
            || merge_author(&self.clone_config),
        )?;
        let push = match permit {
            Some((tracking, permit)) => (Some(store.tip()?) != tracking).then_some(permit),
            None => None,
        };
        if joined || changed_refs != 0 {
            let pinned = PinnedState::read(store.head()?, schema)?;
            pinned.save_lookup_index(schema, |warning| {
                diagnostics.warn(warning);
            });
        }
        Ok(Integrated { changed_refs, push })
    }
}

/// A no-op or push-only sync still refuses damage already present locally.
fn check_local_history(snapshot: &Snapshot<'_>, schema: &Schema) -> Result<(), Error> {
    for ty in [EntityType::Identity, EntityType::Project, EntityType::Task] {
        for StoredLog {
            entity, records, ..
        } in snapshot.logs(ty)?
        {
            schema
                .read_log(ty, entity, records)
                .and_then(|log| log.check_references(|kind, id| snapshot.contains(kind, id)))
                .map_err(|source| trail_entity::Error::Log { entity, source })?;
        }
    }
    Ok(())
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
