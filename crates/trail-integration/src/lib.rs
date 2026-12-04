//! Brings fetched refs into this repository's: judges each history that comes
//! in by the schema, finds the conflicts that a merge makes, and keeps the
//! operation index up with the refs.

mod detector;

use std::path::PathBuf;

use trail_backend_gix::TrackingTips;
use trail_layout::{RemoteName, StoreRef};
use trail_op::EntityType;
use trail_opindex::SaveError;
use trail_schema::Schema;
use trail_store::{Integration, Locked, MergeAuthor, RefObserver};

use detector::Detector;

/// A remote and the copy of its refs that a fetch made.
pub struct SyncSource {
    pub remote: RemoteName,
    pub tracking: TrackingTips,
}

#[derive(Debug, thiserror::Error)]
pub enum Error<E> {
    #[error(transparent)]
    Store(#[from] trail_store::Error),
    #[error(transparent)]
    Index(#[from] trail_opindex::Error),
    /// Nobody can sign the commit that combines changes.
    #[error(transparent)]
    Author(E),
}

/// A type comes after the types whose entities it names.
const ORDER: [EntityType; 3] = [EntityType::Identity, EntityType::Project, EntityType::Task];

/// Takes each of `sources` into the store of `lock`, in order, and returns how
/// many ref movements that made. `author` is asked only when a merge needs a
/// commit.
pub fn integrate<E>(
    lock: &Locked<'_>,
    sources: &[SyncSource],
    schema: &Schema,
    index_path: PathBuf,
    report: impl Fn(&SaveError) + Clone + 'static,
    observer: &mut dyn RefObserver,
    mut author: impl FnMut() -> Result<MergeAuthor, E>,
) -> Result<usize, Error<E>> {
    let store = lock.store();
    let mut detector = Detector::new(schema, index_path, report);
    let mut signature = None;
    let mut changed_refs = 0;
    for source in sources {
        for ty in ORDER {
            let tip = source.tracking.tip(StoreRef::Entity(ty));
            let receipt = match lock.integrate(ty, tip, &mut detector, observer)? {
                Integration::Unchanged => continue,
                Integration::Adopted(receipt) | Integration::FastForwarded(receipt) => receipt,
                Integration::Diverged(merge) => {
                    let signature = match &signature {
                        Some(signature) => signature,
                        None => signature.insert(author().map_err(Error::Author)?),
                    };
                    merge.commit(signature, observer)?
                }
            };
            detector.index(store)?.moved(store, ty, receipt.new)?;
            changed_refs += 1;
        }
    }
    Ok(changed_refs)
}
