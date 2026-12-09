use gix::objs::Kind;
use trail_object_id::ObjectId;

use crate::{Commit, Entry, Error, decode_commit, object_id, raw, read_error};

/// Read-only access to the commits, trees, and blobs of a Git object store.
pub struct Objects<'a> {
    pub(crate) repo: &'a gix::Repository,
}

impl Objects<'_> {
    pub fn commit(&self, id: ObjectId) -> Result<Commit, Error> {
        let commit = self
            .repo
            .find_commit(raw(id))
            .map_err(|source| read_error(Kind::Commit, id, source))?;
        decode_commit(&commit.data).map_err(|source| Error::ReadObject {
            kind: Kind::Commit,
            id,
            source,
        })
    }

    pub fn tree(&self, id: ObjectId) -> Result<Vec<Entry>, Error> {
        let tree = self
            .repo
            .find_tree(raw(id))
            .map_err(|source| read_error(Kind::Tree, id, source))?;
        tree.iter()
            .map(|entry| {
                let entry = entry.map_err(|source| read_error(Kind::Tree, id, source))?;
                Ok(Entry {
                    name: entry.filename().to_vec(),
                    mode: entry.mode().value(),
                    id: object_id(entry.object_id())
                        .map_err(|source| read_error(Kind::Tree, id, source))?,
                })
            })
            .collect()
    }

    pub fn blob(&self, id: ObjectId) -> Result<Vec<u8>, Error> {
        let mut blob = self
            .repo
            .find_blob(raw(id))
            .map_err(|source| read_error(Kind::Blob, id, source))?;
        Ok(std::mem::take(&mut blob.data))
    }
}
