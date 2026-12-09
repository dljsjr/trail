use std::collections::BTreeSet;

use trail_backend_gix::{BLOB_MODE, Commit, CommitMeta, Entry, Git};
use trail_config::{Config, FILE_NAME};
use trail_layout::RemoteName;
use trail_nonce::Nonce;
use trail_object_id::ObjectId;

use crate::{Error, HeldLock, Movement, RefObserver, move_ref};

pub(crate) struct ConfigBlob {
    pub id: ObjectId,
    pub value: Config,
}

pub(crate) fn read_at(backend: &Git, id: ObjectId) -> Result<Config, Error> {
    let entries = backend.tree(backend.commit(id)?.tree)?;
    Ok(read_config(backend, id, &entries)?.value)
}

pub(crate) fn read_config(
    backend: &Git,
    id: ObjectId,
    entries: &[Entry],
) -> Result<ConfigBlob, Error> {
    let entry = entries
        .iter()
        .find(|entry| entry.name == FILE_NAME)
        .filter(|entry| entry.mode == BLOB_MODE)
        .ok_or(Error::ConfigTree { commit: id })?;
    let bytes = backend.blob(entry.id)?;
    let value = Config::parse(&bytes).map_err(|source| match source {
        trail_config::Error::NewerFormat(format) => Error::NewerConfig(format),
        source => Error::ConfigBytes { commit: id, source },
    })?;
    Ok(ConfigBlob {
        id: entry.id,
        value,
    })
}

pub(crate) fn refuse_unjoined_data(backend: &Git) -> Result<(), Error> {
    let mut remotes = BTreeSet::new();
    let mut unnamed = None;
    for name in backend.tracking_refs()? {
        match RemoteName::of_tracking_ref(&name) {
            Some(Ok(remote)) => {
                remotes.insert(remote);
            }
            Some(Err(_)) => unnamed = Some(name),
            None => {}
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

pub(crate) fn create(
    backend: &Git,
    lock: &HeldLock<'_>,
    meta: &CommitMeta<'_>,
    observer: &mut dyn RefObserver,
) -> Result<(), Error> {
    if backend.tip()?.is_some() {
        return Err(Error::AlreadyInitialized);
    }
    refuse_unjoined_data(backend)?;
    let config = Config {
        store: Nonce::generate()?,
    };
    let guard = &lock.guard;
    let id = backend.write_blob(guard, &config.encode())?;
    let tree = backend.write_tree(
        guard,
        vec![Entry {
            name: FILE_NAME.to_vec(),
            mode: BLOB_MODE,
            id,
        }],
    )?;
    let commit = backend.write_commit(
        guard,
        Commit {
            tree,
            parents: Vec::new(),
        },
        meta,
    )?;
    move_ref(
        backend,
        lock,
        None,
        commit,
        Movement::KnownIntroductions { appended: &[] },
        observer,
    )
}
