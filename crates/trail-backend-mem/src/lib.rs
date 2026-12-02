use std::{
    collections::HashMap,
    fmt::Display,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
};

use trail_backend::{Backend, Commit, CommitMeta, Entry, Swap, TREE_MODE, TrackingTips};
use trail_layout::{RemoteName, StoreRef};

/// Clones share objects, refs, and the writer lock.
#[derive(Clone, Default)]
pub struct Mem(Arc<Repository>);

#[derive(Default)]
struct Repository {
    lock: Mutex<()>,
    data: Mutex<Data>,
}

#[derive(Default)]
struct Data {
    refs: HashMap<&'static str, u64>,
    objects: Vec<Object>,
}

#[derive(PartialEq, Eq)]
enum Object {
    Blob(Vec<u8>),
    Tree(Vec<Entry<u64>>),
    Commit(Commit<u64>, Meta),
}

#[derive(PartialEq, Eq)]
struct Meta {
    name: String,
    email: String,
    seconds: i64,
    message: String,
}

#[derive(Debug, thiserror::Error)]
#[error("Object {0} doesn't exist or isn't a {1}")]
pub struct Error(u64, &'static str);

impl Mem {
    fn write(&self, object: Object) -> u64 {
        let mut data = self.0.data.lock().unwrap();
        if let Some(index) = data.objects.iter().position(|old| *old == object) {
            index as u64
        } else {
            let id = data.objects.len() as u64;
            data.objects.push(object);
            id
        }
    }
}

impl Backend for Mem {
    type Id = u64;
    type Guard<'a> = MutexGuard<'a, ()>;
    type Error = Error;

    fn lock(&self, _waiting: impl FnOnce(&dyn Display)) -> Result<Self::Guard<'_>, Error> {
        Ok(self.0.lock.lock().unwrap())
    }

    fn tracking_refs(&self) -> Result<Vec<String>, Error> {
        Ok(Vec::new())
    }

    fn tracking_tips(&self, _remote: &RemoteName) -> Result<TrackingTips<u64>, Error> {
        Ok(std::iter::empty().collect())
    }

    fn tip(&self, name: StoreRef) -> Result<Option<u64>, Error> {
        Ok(self.0.data.lock().unwrap().refs.get(name.as_str()).copied())
    }

    fn commit(&self, id: u64) -> Result<Commit<u64>, Error> {
        match self.0.data.lock().unwrap().objects.get(id as usize) {
            Some(Object::Commit(commit, _)) => Ok(commit.clone()),
            _ => Err(Error(id, "commit")),
        }
    }

    fn tree(&self, id: u64) -> Result<Vec<Entry<u64>>, Error> {
        match self.0.data.lock().unwrap().objects.get(id as usize) {
            Some(Object::Tree(entries)) => Ok(entries.clone()),
            _ => Err(Error(id, "tree")),
        }
    }

    fn blob(&self, id: u64) -> Result<Vec<u8>, Error> {
        match self.0.data.lock().unwrap().objects.get(id as usize) {
            Some(Object::Blob(bytes)) => Ok(bytes.clone()),
            _ => Err(Error(id, "blob")),
        }
    }

    fn write_blob(&self, _guard: &Self::Guard<'_>, bytes: &[u8]) -> Result<u64, Error> {
        Ok(self.write(Object::Blob(bytes.to_vec())))
    }

    fn write_tree(
        &self,
        _guard: &Self::Guard<'_>,
        mut entries: Vec<Entry<u64>>,
    ) -> Result<u64, Error> {
        entries.sort_by_cached_key(|entry| {
            let mut key = entry.name.clone();
            if entry.mode == TREE_MODE {
                key.push(b'/');
            }
            key
        });
        Ok(self.write(Object::Tree(entries)))
    }

    fn write_commit(
        &self,
        _guard: &Self::Guard<'_>,
        value: Commit<u64>,
        meta: &CommitMeta<'_>,
    ) -> Result<u64, Error> {
        Ok(self.write(Object::Commit(
            value,
            Meta {
                name: meta.name.to_owned(),
                email: meta.email.to_owned(),
                seconds: meta.seconds,
                message: meta.message.to_owned(),
            },
        )))
    }

    fn compare_and_swap(
        &self,
        _guard: &Self::Guard<'_>,
        name: StoreRef,
        expected: Option<u64>,
        new: u64,
    ) -> Result<Swap<u64>, Error> {
        let mut data = self.0.data.lock().unwrap();
        let actual = data.refs.get(name.as_str()).copied();
        if actual != expected {
            return Ok(Swap::Stale { actual });
        }
        data.refs.insert(name.as_str(), new);
        Ok(Swap::Moved)
    }

    fn gc_pid(&self) -> Option<PathBuf> {
        None
    }

    fn read_back(&self, _guard: &Self::Guard<'_>, commit: u64) -> Result<(), Error> {
        // Objects in memory are never lost, so there is nothing to write again.
        let commit = self.commit(commit)?;
        for parent in commit.parents {
            self.commit(parent)?;
        }
        self.tree(commit.tree)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_object_is_named_with_the_kind_that_was_asked_for() {
        assert_eq!(
            Error(7, "tree").to_string(),
            "Object 7 doesn't exist or isn't a tree"
        );
    }
}
