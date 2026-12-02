use std::collections::BTreeSet;

use trail_backend::{BLOB_MODE, Backend, Commit, CommitMeta, Entry};
use trail_config::{Config, FILE_NAME, MinKeyLength};
use trail_layout::{RemoteName, StoreRef};
use trail_nonce::Nonce;

use crate::{Error, HeldLock, Movement, RefObserver, move_ref};

const REF: StoreRef = StoreRef::Config;

pub(crate) fn read<B: Backend>(backend: &B) -> Result<Config, Error> {
    let Some(id) = backend.tip(REF).map_err(Error::backend)? else {
        refuse_unjoined_data(backend)?;
        return Err(Error::MissingConfig);
    };
    read_at(backend, id)
}

pub(crate) fn read_at<B: Backend>(backend: &B, id: B::Id) -> Result<Config, Error> {
    let commit = backend.commit(id).map_err(Error::backend)?;
    if !commit.parents.is_empty() {
        return Err(Error::ConfigParents(id.to_string()));
    }
    let entries = backend.tree(commit.tree).map_err(Error::backend)?;
    let [entry] = entries.as_slice() else {
        return Err(Error::ConfigTree {
            commit: id.to_string(),
        });
    };
    if entry.name != FILE_NAME || entry.mode != BLOB_MODE {
        return Err(Error::ConfigTree {
            commit: id.to_string(),
        });
    }
    let bytes = backend.blob(entry.id).map_err(Error::backend)?;
    Config::parse(&bytes).map_err(|source| match source {
        trail_config::Error::NewerFormat(format) => Error::NewerConfig(format),
        source => Error::ConfigBytes {
            commit: id.to_string(),
            source,
        },
    })
}

/// Refuses a repository without a config that has fetched a remote's Trail
/// data, which only a sync can join (SDD D26). Names the remotes that a sync
/// can name, and a ref itself only if no ref names such a remote.
fn refuse_unjoined_data<B: Backend>(backend: &B) -> Result<(), Error> {
    let mut remotes = BTreeSet::new();
    let mut unnamed = None;
    for name in backend.tracking_refs().map_err(Error::backend)? {
        match RemoteName::of_tracking_ref(&name) {
            Ok(remote) => {
                remotes.insert(remote);
            }
            Err(_) => unnamed = Some(name),
        }
    }
    let mut remotes = remotes.into_iter();
    match (remotes.next(), unnamed) {
        (Some(first), _) => Err(Error::TrackedStore {
            first,
            rest: remotes.collect(),
        }),
        (None, Some(name)) => Err(Error::TrackingRefName(name)),
        (None, None) => Ok(()),
    }
}

pub(crate) fn refuse_orphaned_refs<B: Backend>(backend: &B) -> Result<(), Error> {
    let mut orphaned = backend
        .entity_tips()
        .map_err(Error::backend)?
        .into_iter()
        .map(|(name, _)| name);
    if let Some(first) = orphaned.next() {
        return Err(Error::OrphanedRefs {
            first,
            rest: orphaned.collect(),
        });
    }
    Ok(())
}

pub(crate) fn create<'a, B: Backend + 'a>(
    backend: &B,
    lock: &HeldLock<'a, B>,
    min_key_length: MinKeyLength,
    meta: &CommitMeta<'_>,
    observer: &mut dyn RefObserver<B::Id>,
) -> Result<Config, Error> {
    if backend.tip(REF).map_err(Error::backend)?.is_some() {
        return Err(Error::AlreadyInitialized);
    }
    refuse_unjoined_data(backend)?;
    refuse_orphaned_refs(backend)?;
    let config = Config {
        min_key_length,
        store: Nonce::generate(),
    };
    let guard = &lock.guard;
    let id = backend
        .write_blob(guard, &config.encode())
        .map_err(Error::backend)?;
    let entries = vec![Entry {
        name: FILE_NAME.to_vec(),
        mode: BLOB_MODE,
        id,
    }];
    let tree = backend.write_tree(guard, entries).map_err(Error::backend)?;
    let commit = backend
        .write_commit(
            guard,
            Commit {
                tree,
                parents: Vec::new(),
            },
            meta,
        )
        .map_err(Error::backend)?;
    move_ref(backend, lock, REF, None, commit, Movement::Moved, observer)?;
    Ok(config)
}
