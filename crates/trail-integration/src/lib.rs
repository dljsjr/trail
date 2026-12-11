//! Brings fetched refs into this repository's: judges each history that comes
//! in by the schema and finds the conflicts that a merge makes.

mod causality;
mod detector;

use std::fmt::Display;

use trail_backend_gix::Git;
use trail_cache::Projected;
use trail_layout::RemoteName;
use trail_object_id::ObjectId;
use trail_schema::Schema;
use trail_store::{Integration, Locked, LogReads, MergeAuthor, MergeObserver, Opened, Store};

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
    /// Nobody can sign the commit that combines changes.
    #[error(transparent)]
    Author(E),
}

pub fn open_or_join(
    backend: Git,
    source: &SyncSource,
    schema: &Schema,
    waiting: impl Fn(&dyn Display),
) -> Result<(Store, Option<Vec<Projected>>), trail_store::Error> {
    let mut detector = Detector {
        schema,
        hints: Vec::new(),
    };
    match Store::open_or_join(
        backend,
        &source.remote,
        source.tracking,
        waiting,
        &mut detector,
    )? {
        Opened::Existing(store) => Ok((store, None)),
        Opened::Joined(store) => Ok((store, Some(detector.hints))),
    }
}

/// Takes each of `sources` into the store of `lock`, in order, and returns how
/// many ref movements that made. `author` is asked only when a merge needs a
/// commit.
pub fn integrate<'source, E>(
    lock: &Locked<'_>,
    sources: impl IntoIterator<Item = &'source SyncSource>,
    schema: &Schema,
    mut author: impl FnMut() -> Result<MergeAuthor, E>,
) -> Result<(usize, Vec<Projected>), Error<E>> {
    let mut reads = LogReads::default();
    let mut detector = Detector {
        schema,
        hints: Vec::new(),
    };
    let mut signature = None;
    let mut changed_refs = 0;
    for source in sources {
        let Some(tip) = source.tracking else { continue };
        match lock.integrate(tip, &mut detector, &mut reads)? {
            Integration::Unchanged => continue,
            Integration::FastForwarded(_) => (),
            Integration::Diverged(merge) => {
                let signature = match &signature {
                    Some(signature) => signature,
                    None => signature.insert(author().map_err(Error::Author)?),
                };
                for log in merge.combined_logs()? {
                    let (ty, log) = log?;
                    let entity = log.entity();
                    detector.check(ty, log).map_err(|source| {
                        trail_store::Error::MergeObserver {
                            entity,
                            source: source.into(),
                        }
                    })?;
                }
                merge.commit(signature)?;
            }
        }
        changed_refs += 1;
    }
    Ok((changed_refs, detector.hints))
}
