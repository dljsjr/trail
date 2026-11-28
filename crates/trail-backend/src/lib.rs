use std::{collections::BTreeSet, error::Error, fmt::Display};

use trail_layout::StoreRef;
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

pub trait Backend {
    type Id: Copy + Eq + Ord + std::hash::Hash + std::fmt::Debug + Display;
    type Error: Error + Send + Sync + 'static;
    type Guard<'a>
    where
        Self: 'a;

    fn lock(&self, waiting: impl FnOnce(&dyn Display)) -> Result<Self::Guard<'_>, Self::Error>;

    fn tip(&self, name: StoreRef) -> Result<Option<Self::Id>, Self::Error>;
    fn commit(&self, id: Self::Id) -> Result<Commit<Self::Id>, Self::Error>;
    fn tree(&self, id: Self::Id) -> Result<Vec<Entry<Self::Id>>, Self::Error>;
    fn blob(&self, id: Self::Id) -> Result<Vec<u8>, Self::Error>;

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

    fn is_ancestor(&self, ancestor: Self::Id, descendant: Self::Id) -> Result<bool, Self::Error> {
        let mut pending = vec![descendant];
        let mut seen = BTreeSet::new();
        while let Some(id) = pending.pop() {
            if id == ancestor {
                return Ok(true);
            }
            if seen.insert(id) {
                pending.extend(self.commit(id)?.parents);
            }
        }
        Ok(false)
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
}
