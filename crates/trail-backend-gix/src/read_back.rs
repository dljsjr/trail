use gix::objs::{Find, FindExt, Kind};
use trail_backend::Commit;
use trail_object_id::ObjectId;

use crate::{Error, Git, Guard, decode_commit, raw};

pub(crate) fn read_back(git: &Git, guard: &Guard, commit: ObjectId) -> Result<(), Error> {
    let objects = git.repo.objects.store_ref().path();
    // The repository's own view can still map a pack that a gc deleted.
    let disk =
        gix::odb::at(objects, gix::hash::Kind::Sha1).map_err(|source| Error::ObjectStore {
            path: objects.to_owned(),
            source,
        })?;
    let mut lost = false;
    let mut buffer = Vec::new();
    for (id, object) in guard.written.borrow_mut().iter_mut() {
        let found = disk
            .try_find(&raw(*id), &mut buffer)
            .map_err(|source| unreadable(object.kind, *id, source))?;
        if found.is_none() {
            git.write_known(object.kind, &object.bytes, *id)?;
            object.synced = false;
            lost = true;
        }
    }
    if lost {
        let syncer = git.syncer();
        git.sync_objects(guard, &syncer)?;
        // The ref already names these objects, so no ref flush follows.
        syncer.flush(objects)?;
    }
    guard.written.borrow_mut().clear();
    confirm_readable(&disk, commit)
}

/// Reads `commit`, its tree, and its parents.
fn confirm_readable(disk: &gix::odb::Handle, commit: ObjectId) -> Result<(), Error> {
    let mut buffer = Vec::new();
    let mut read_commit = |id: ObjectId| {
        let data = disk
            .find(&raw(id), &mut buffer)
            .map_err(|source| unreadable(Kind::Commit, id, source))?;
        decode_commit(data.data).map_err(|source| unreadable(Kind::Commit, id, source))
    };
    let Commit { tree, parents } = read_commit(commit)?;
    for parent in parents {
        read_commit(parent)?;
    }
    disk.find_tree(&raw(tree), &mut buffer)
        .map_err(|source| unreadable(Kind::Tree, tree, source))?;
    Ok(())
}

fn unreadable(
    kind: Kind,
    id: ObjectId,
    source: impl Into<Box<dyn std::error::Error + Send + Sync>>,
) -> Error {
    Error::ReadBack {
        kind,
        id,
        source: source.into(),
    }
}
