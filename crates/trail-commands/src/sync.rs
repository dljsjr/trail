use std::path::PathBuf;

use trail_backend_gix::TrackingTips;
use trail_config::{ConfigMatch, PushPermit};
use trail_layout::{RemoteName, StoreRef};
use trail_log::Log;
use trail_op::{EntityType, Record};
use trail_opindex::{OpIndex, SaveError};
use trail_store::{Integration, MergeAuthor, MergeLog, MergeObserver, Store, StoredLog};

use crate::{BoxError, Error, IdentityConfig, Session, TaskFiles, now};

#[derive(Debug)]
pub struct SyncReport {
    pub remote: RemoteName,
    pub joined: bool,
    pub integrated: usize,
    pub pushed: usize,
}

pub struct Integrated {
    pub changed_refs: usize,
    pub push: Option<PushPermit>,
}

const ORDER: [EntityType; 3] = [EntityType::Identity, EntityType::Project, EntityType::Task];

impl<C: IdentityConfig, R: TaskFiles> Session<C, R> {
    pub fn integrate(
        &mut self,
        remote: &RemoteName,
        tracking: &TrackingTips,
        index_path: PathBuf,
        unsaved: impl Fn(&SaveError) + 'static,
    ) -> Result<Integrated, Error> {
        let (mut session, (permit, mut needs_push)) =
            self.lock_with(|store, _| match store.compare_config(remote, tracking)? {
                ConfigMatch::Same(permit) => Ok((permit, false)),
                ConfigMatch::Empty(permit) => Ok((permit, true)),
                ConfigMatch::Join(_) | ConfigMatch::NoStore => {
                    // Another tool removed the config after this session was opened.
                    Err(trail_store::Error::MissingConfig.into())
                }
            })?;
        let store = session.store;
        let mut detector = Detector {
            load: Some(move || OpIndex::load(index_path, unsaved, store)),
            index: None,
        };
        let mut changed_refs = 0;
        for ty in ORDER {
            let name = StoreRef::Entity(ty);
            let tip = tracking.tip(name);
            let author = || {
                let git = session.config.user()?;
                Ok(MergeAuthor {
                    name: git.name().to_owned(),
                    email: git.email().to_owned(),
                    seconds: (now()? / 1000).try_into().expect("seconds fit i64"),
                })
            };
            let result =
                session
                    .lock
                    .integrate(ty, tip, author, &mut detector, session.observer)?;
            match result {
                Integration::Unchanged => {}
                Integration::Adopted(receipt)
                | Integration::FastForwarded(receipt)
                | Integration::Merged(receipt) => {
                    detector.index()?.moved(store, ty, receipt.new)?;
                    changed_refs += 1;
                }
            }
            needs_push |= session.store.tip(name)? != tip;
        }
        session.finish()?;
        Ok(Integrated {
            changed_refs,
            push: needs_push.then_some(permit),
        })
    }
}

struct Detector<F> {
    load: Option<F>,
    index: Option<OpIndex>,
}

impl<F: FnOnce() -> Result<OpIndex, trail_store::Error>> Detector<F> {
    fn index(&mut self) -> Result<&mut OpIndex, trail_store::Error> {
        if let Some(load) = self.load.take() {
            self.index = Some(load()?);
        }
        // A load error ends the sync, so the detector is never reused after one.
        Ok(self.index.as_mut().expect("the first use loaded the index"))
    }
}

impl<F> MergeObserver for Detector<F>
where
    F: FnOnce() -> Result<OpIndex, trail_store::Error>,
{
    type Error = BoxError;

    fn check(&mut self, ty: EntityType, log: &StoredLog) -> Result<(), BoxError> {
        Log::new(ty, log.records.iter().cloned())?;
        Ok(())
    }

    fn augment(&mut self, store: &Store, log: MergeLog<'_>) -> Result<Vec<Record>, BoxError> {
        let merged = Log::new(log.entity_type, log.records.iter().cloned())?;
        let causality = self.index()?.causality(store, log.entity_type, log.tips)?;
        Ok(trail_conflict_detect::detect(
            &merged, log.added, &causality,
        )?)
    }
}
