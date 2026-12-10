//! Brings fetched refs into this repository's: judges each history that comes
//! in by the schema, finds the conflicts that a merge makes, and keeps the
//! operation index up with the refs.

mod causality;
mod detector;

use std::{fmt::Display, path::PathBuf};

use trail_backend_gix::Git;
use trail_layout::RemoteName;
use trail_object_id::ObjectId;
use trail_opindex::SaveError;
use trail_schema::Schema;
use trail_store::{Integration, Locked, LogReads, MergeAuthor, Opened, RefObserver, Store};

use detector::Detector;

/// A remote and the copy of its refs that a fetch made.
pub struct SyncSource {
    pub remote: RemoteName,
    pub tracking: Option<ObjectId>,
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

pub struct CheckedReads<'a> {
    pub schema: &'a Schema,
    pub histories: &'a mut LogReads,
}

pub fn open_or_join<E>(
    backend: Git,
    source: &SyncSource,
    reads: CheckedReads<'_>,
    index_dir: PathBuf,
    report: impl Fn(&SaveError) + Clone + 'static,
    waiting: impl Fn(&dyn Display),
) -> Result<(Store, bool), Error<E>> {
    let mut detector = Detector::new(reads.schema, index_dir, report);
    match Store::open_or_join(
        backend,
        &source.remote,
        source.tracking,
        waiting,
        &mut detector,
        reads.histories,
    )? {
        Opened::Existing(store) => Ok((store, false)),
        Opened::Joined(joined) => {
            detector.index(joined.store())?;
            Ok((joined.into_store(), true))
        }
    }
}

/// Takes each of `sources` into the store of `lock`, in order, and returns how
/// many ref movements that made. `author` is asked only when a merge needs a
/// commit.
pub fn integrate<'source, E>(
    lock: &Locked<'_>,
    sources: impl IntoIterator<Item = &'source SyncSource>,
    reads: CheckedReads<'_>,
    index_dir: PathBuf,
    report: impl Fn(&SaveError) + Clone + 'static,
    observer: &mut dyn RefObserver,
    mut author: impl FnMut() -> Result<MergeAuthor, E>,
) -> Result<usize, Error<E>> {
    let store = lock.store();
    let mut detector = Detector::new(reads.schema, index_dir, report);
    let mut signature = None;
    let mut changed_refs = 0;
    for source in sources {
        let Some(tip) = source.tracking else { continue };
        let receipt = match lock.integrate(tip, &mut detector, observer, reads.histories)? {
            Integration::Unchanged => continue,
            Integration::FastForwarded(receipt) => receipt,
            Integration::Diverged(merge) => {
                let signature = match &signature {
                    Some(signature) => signature,
                    None => signature.insert(author().map_err(Error::Author)?),
                };
                merge.commit(signature, observer)?
            }
        };
        detector.index(store)?.moved(store, receipt.new)?;
        changed_refs += 1;
    }
    Ok(changed_refs)
}
