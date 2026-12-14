use std::{collections::BTreeSet, num::NonZeroUsize};

use trail_cache::{Cache, Projected, RowData};
use trail_config::PushPermit;
use trail_integration::SyncSource;
use trail_layout::RemoteName;
use trail_store::{Head, Locked, MergeAuthor};
use trail_views::{newly_divergent, retry_on_doubt, warn_once};

use crate::{DivergenceWarning, Error, IdentityConfig, Session, now};

#[derive(Debug)]
pub struct SyncReport {
    pub first_fetched: RemoteName,
    pub also_fetched: Vec<RemoteName>,
    pub joined: bool,
    pub integrated: usize,
    /// The remote that the sync published to, if it was asked to publish.
    pub pushed_to: Option<RemoteName>,
    pub pushed: usize,
}

impl SyncReport {
    /// The source remotes, in order.
    pub fn fetched(&self) -> impl Iterator<Item = &RemoteName> {
        std::iter::once(&self.first_fetched).chain(&self.also_fetched)
    }
}

pub struct Integrated {
    pub changed_refs: usize,
    /// Permission to push, when the destination lacks something.
    pub push: Option<PushPermit>,
}

impl<C: IdentityConfig> Session<C> {
    /// Brings in each of `sources` in order, after comparing all of them and
    /// `destination` with this repository's data. `adopted` holds the cache
    /// projections checked during adoption, before this session opened.
    pub fn integrate<'source>(
        &self,
        sources: impl Clone + Iterator<Item = &'source SyncSource>,
        destination: Option<&SyncSource>,
        adopted: Option<Vec<Projected>>,
    ) -> Result<Integrated, Error> {
        let diagnostics = &self.diagnostics;
        let store = &self.store;
        let schema = &self.schema;
        let lock = store.lock(|message| diagnostics.progress(message))?;
        let mut permit = None;
        for source in sources.clone() {
            let allowed = store.compare_config(&source.remote, source.tracking)?;
            if destination.is_some_and(|push| {
                push.remote == source.remote && push.tracking == source.tracking
            }) {
                permit = Some((source.tracking, allowed));
            }
        }
        if permit.is_none()
            && let Some(push) = destination
        {
            permit = Some((
                push.tracking,
                store.compare_config(&push.remote, push.tracking)?,
            ));
        }
        let local_tip = store.tip()?;
        let may_integrate = sources
            .clone()
            .any(|source| source.tracking.is_some_and(|tip| tip != local_tip));
        let may_push = permit
            .as_ref()
            .is_some_and(|(tracking, _)| *tracking != Some(local_tip));
        if adopted.is_none() && !may_integrate && !may_push {
            return Ok(Integrated {
                changed_refs: 0,
                push: None,
            });
        }
        let before = (adopted.is_none() && may_integrate)
            .then(|| lock.head())
            .transpose()?;
        let (changed_refs, hints) = trail_integration::integrate(&lock, sources, schema, || {
            merge_author(&self.clone_config)
        })?;
        let push = match permit {
            Some((tracking, permit)) => (Some(store.tip()?) != tracking).then_some(permit),
            None => None,
        };
        if adopted.is_some() || changed_refs != 0 || push.is_some() {
            self.refresh_and_report(&lock, before.as_ref(), adopted, hints)?;
        }
        Ok(Integrated { changed_refs, push })
    }

    fn refresh_and_report(
        &self,
        lock: &Locked<'_>,
        before: Option<&Head<'_>>,
        adopted: Option<Vec<Projected>>,
        hints: Vec<Projected>,
    ) -> Result<(), Error> {
        // Each changed log is checked before it is adopted or integrated, so
        // its task is in the hints even when a merge combined both sides.
        let changed: BTreeSet<_> = adopted
            .iter()
            .flatten()
            .chain(&hints)
            .filter_map(|hint| {
                let row = hint.row();
                matches!(row.data, RowData::Task(_)).then_some(row.id)
            })
            .collect();
        let schema = &self.schema;
        let warn = warn_once(|warning: &trail_cache::Warning| self.diagnostics.warn(warning));
        let (_, mut cache) = Cache::refresh(
            lock,
            schema,
            adopted.into_iter().flatten().chain(hints),
            &warn,
        )
        .map_err(trail_views::Error::from)?;
        let count = retry_on_doubt(
            |rebuild| {
                if rebuild {
                    (_, cache) = Cache::rebuild(lock, schema, &warn)?;
                }
                newly_divergent(before, &cache, &changed)
            },
            |error| matches!(error, trail_views::Error::CacheDoubt(_)),
        )?;
        if let Some(count) = NonZeroUsize::new(count) {
            self.diagnostics.warn(&DivergenceWarning::Synced(count));
        }
        Ok(())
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
