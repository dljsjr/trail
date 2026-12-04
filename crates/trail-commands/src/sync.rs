use std::{path::PathBuf, rc::Rc};

use trail_backend_gix::TrackingTips;
use trail_config::{ConfigMatch, PushPermit};
use trail_layout::{RemoteName, StoreRef};
use trail_op::{EntityType, Record};
use trail_opindex::OpIndex;
use trail_recovery::{Recover, Recovery};
use trail_schema::Schema;
use trail_store::{Integration, MergeAuthor, MergeLog, MergeObserver, Store, StoredLog};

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

/// A remote and the copy of its refs that a fetch made.
pub struct SyncSource {
    pub remote: RemoteName,
    pub tracking: TrackingTips,
}

pub struct Integrated {
    pub changed_refs: usize,
    /// Permission to push, when the destination lacks something.
    pub push: Option<PushPermit>,
}

const ORDER: [EntityType; 3] = [EntityType::Identity, EntityType::Project, EntityType::Task];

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
        let store = session.store;
        let mut detector = Detector {
            schema: session.schema,
            load: || {
                let diagnostics = Rc::clone(&diagnostics);
                OpIndex::load(
                    index_path.clone(),
                    move |error| diagnostics.warn(error),
                    store,
                )
            },
            index: None,
        };
        let mut author = None;
        let mut changed_refs = 0;
        for source in sources {
            for ty in ORDER {
                let tip = source.tracking.tip(StoreRef::Entity(ty));
                let result = session
                    .lock
                    .integrate(ty, tip, &mut detector, session.observer)?;
                let receipt = match result {
                    Integration::Unchanged => continue,
                    Integration::Adopted(receipt) | Integration::FastForwarded(receipt) => receipt,
                    Integration::Diverged(merge) => {
                        let author = match &author {
                            Some(author) => author,
                            None => author.insert(merge_author(session.config)?),
                        };
                        merge.commit(author, session.observer)?
                    }
                };
                detector.index()?.moved(store, ty, receipt.new)?;
                changed_refs += 1;
            }
        }
        session.finish()?;
        let push = match permit {
            Some((destination, (permit, empty))) => {
                let mut lacks = empty;
                for ty in ORDER {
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

/// Why a brought log can't be judged or combined.
#[derive(Debug, thiserror::Error)]
enum DetectorError {
    #[error(transparent)]
    Log(#[from] trail_schema::LogError),
    #[error(transparent)]
    Index(#[from] trail_opindex::Error),
    #[error(transparent)]
    Detection(#[from] trail_conflict_detect::Error),
}

impl Recover for DetectorError {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::Index(error) => error.recovery(),
            Self::Detection(error) => error.recovery(),
            Self::Log(_) => None,
        }
    }
}

struct Detector<'a, F> {
    schema: &'a Schema,
    load: F,
    index: Option<OpIndex>,
}

impl<F: FnMut() -> Result<OpIndex, trail_opindex::Error>> Detector<'_, F> {
    fn index(&mut self) -> Result<&mut OpIndex, trail_opindex::Error> {
        Ok(match &mut self.index {
            Some(index) => index,
            empty => empty.insert((self.load)()?),
        })
    }
}

impl<F> MergeObserver for Detector<'_, F>
where
    F: FnMut() -> Result<OpIndex, trail_opindex::Error>,
{
    type Error = DetectorError;

    fn check(&mut self, ty: EntityType, log: &StoredLog) -> Result<(), DetectorError> {
        self.schema
            .read_log(ty, log.entity, log.records.iter().cloned())?;
        Ok(())
    }

    fn augment(&mut self, store: &Store, log: MergeLog<'_>) -> Result<Vec<Record>, DetectorError> {
        let merged =
            self.schema
                .read_log(log.entity_type, log.entity, log.records.iter().cloned())?;
        let causality = self.index()?.causality(store, log.entity_type, log.tips)?;
        Ok(trail_conflict_detect::detect(
            &merged, log.added, &causality,
        )?)
    }
}
