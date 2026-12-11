use trail_config::PushPermit;
use trail_integration::SyncSource;
use trail_layout::RemoteName;
use trail_op::EntityType;
use trail_schema::Schema;
use trail_store::{LogReads, MergeAuthor, Snapshot};
use trail_views::PinnedState;

use crate::{Error, IdentityConfig, Session, now};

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
    /// `destination` with this repository's data. `joined` marks an adoption
    /// that took place before this session opened.
    pub fn integrate<'source>(
        &mut self,
        sources: impl Clone + Iterator<Item = &'source SyncSource>,
        destination: Option<&SyncSource>,
        joined: bool,
        mut reads: LogReads,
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
        if !joined && !may_integrate && !may_push {
            return Ok(Integrated {
                changed_refs: 0,
                push: None,
            });
        }
        let local = store.snapshot_at(local_tip)?;
        check_local_history(
            &local,
            schema,
            (joined || may_integrate).then_some(&mut reads),
        )?;
        let changed_refs =
            trail_integration::integrate(&lock, sources, schema, &mut reads, || {
                merge_author(&self.clone_config)
            })?;
        let push = match permit {
            Some((tracking, permit)) => (Some(store.tip()?) != tracking).then_some(permit),
            None => None,
        };
        if joined || changed_refs != 0 {
            let pinned = PinnedState::read(store.head()?, schema, reads)?;
            pinned.save_lookup_index(schema, |warning| {
                diagnostics.warn(warning);
            });
        }
        Ok(Integrated { changed_refs, push })
    }
}

/// A no-op or push-only sync still refuses damage already present locally.
fn check_local_history(
    snapshot: &Snapshot<'_>,
    schema: &Schema,
    mut reads: Option<&mut LogReads>,
) -> Result<(), Error> {
    for ty in [EntityType::Identity, EntityType::Project, EntityType::Task] {
        let check = |entity, records| {
            schema
                .read_log(ty, entity, records)
                .map_err(|source| trail_entity::Error::Log { entity, source })
        };
        match &mut reads {
            Some(reads) => {
                for log in reads.logs(snapshot, ty)? {
                    check(log.entity(), log.records().clone())?;
                }
            }
            None => {
                for log in snapshot.logs(ty)? {
                    let (entity, records) = log.into_parts();
                    check(entity, records)?;
                }
            }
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
