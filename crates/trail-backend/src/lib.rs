use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    error::Error,
    fmt::Display,
    path::PathBuf,
};

use trail_layout::{RemoteName, STORE_REF_PREFIX, StoreRef};
use trail_op::EntityType;

pub const BLOB_MODE: u16 = 0o100644;
pub const TREE_MODE: u16 = 0o040000;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Entry<I> {
    pub name: Vec<u8>,
    pub mode: u16,
    pub id: I,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Commit<I> {
    pub tree: I,
    pub parents: Vec<I>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CommitMeta<'a> {
    pub name: &'a str,
    pub email: &'a str,
    pub seconds: i64,
    pub message: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Swap<I> {
    Moved,
    Stale { actual: Option<I> },
}

#[derive(Debug)]
pub struct TrackingTips<I>(BTreeMap<Vec<u8>, I>);

impl<I: Copy> TrackingTips<I> {
    pub fn tip(&self, name: StoreRef) -> Option<I> {
        let suffix = name.as_str().strip_prefix(STORE_REF_PREFIX).unwrap();
        self.0.get(suffix.as_bytes()).copied()
    }

    pub fn has_non_config_refs(&self) -> bool {
        self.0.len() > usize::from(self.tip(StoreRef::Config).is_some())
    }
}

impl<I> FromIterator<(Vec<u8>, I)> for TrackingTips<I> {
    fn from_iter<T: IntoIterator<Item = (Vec<u8>, I)>>(iter: T) -> Self {
        Self(iter.into_iter().collect())
    }
}

pub trait Backend {
    type Id: Copy + Eq + Ord + std::hash::Hash + std::fmt::Debug + Display + std::str::FromStr;
    type Error: Error + Send + Sync + 'static;
    type Guard<'a>
    where
        Self: 'a;

    fn lock(&self, waiting: impl FnOnce(&dyn Display)) -> Result<Self::Guard<'_>, Self::Error>;

    /// The names of the refs under `refs/trail-remotes/`.
    fn tracking_refs(&self) -> Result<Vec<String>, Self::Error>;
    fn tracking_tips(&self, remote: &RemoteName) -> Result<TrackingTips<Self::Id>, Self::Error>;
    fn tip(&self, name: StoreRef) -> Result<Option<Self::Id>, Self::Error>;
    fn commit(&self, id: Self::Id) -> Result<Commit<Self::Id>, Self::Error>;
    fn tree(&self, id: Self::Id) -> Result<Vec<Entry<Self::Id>>, Self::Error>;
    fn blob(&self, id: Self::Id) -> Result<Vec<u8>, Self::Error>;

    /// Whether `descendant` is `ancestor`, or reaches it through parents.
    fn is_ancestor(&self, ancestor: Self::Id, descendant: Self::Id) -> Result<bool, Self::Error> {
        let mut seen = HashSet::from([descendant]);
        // Nearest first: the ancestor that is asked about is usually close.
        let mut pending = VecDeque::from([descendant]);
        while let Some(id) = pending.pop_front() {
            if id == ancestor {
                return Ok(true);
            }
            let parents = self.commit(id)?.parents;
            pending.extend(parents.into_iter().filter(|&parent| seen.insert(parent)));
        }
        Ok(false)
    }

    fn entity_tips(&self) -> Result<Vec<(StoreRef, Self::Id)>, Self::Error> {
        let mut tips = Vec::new();
        for ty in EntityType::ALL {
            let name = StoreRef::Entity(ty);
            if let Some(id) = self.tip(name)? {
                tips.push((name, id));
            }
        }
        Ok(tips)
    }

    fn write_blob(&self, guard: &Self::Guard<'_>, bytes: &[u8]) -> Result<Self::Id, Self::Error>;
    fn write_tree(
        &self,
        guard: &Self::Guard<'_>,
        entries: Vec<Entry<Self::Id>>,
    ) -> Result<Self::Id, Self::Error>;
    fn write_commit(
        &self,
        guard: &Self::Guard<'_>,
        value: Commit<Self::Id>,
        meta: &CommitMeta<'_>,
    ) -> Result<Self::Id, Self::Error>;

    fn compare_and_swap(
        &self,
        guard: &Self::Guard<'_>,
        name: StoreRef,
        expected: Option<Self::Id>,
        new: Self::Id,
    ) -> Result<Swap<Self::Id>, Self::Error>;

    /// The file in which a running `git gc` names itself, for a repository
    /// that `git gc` can run in.
    fn gc_pid(&self) -> Option<PathBuf>;

    /// Reads back from the object store as it is now, after a ref moved to
    /// `commit`: each object written under `guard`, then `commit`, its tree,
    /// and its parents. An object written under `guard` that the store no
    /// longer holds is written again, durably, from the bytes that the guard
    /// kept. Any object that still can't be read is an error.
    fn read_back(&self, guard: &Self::Guard<'_>, commit: Self::Id) -> Result<(), Self::Error>;
}
