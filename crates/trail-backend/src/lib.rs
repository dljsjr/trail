use std::collections::BTreeMap;

use trail_layout::{STORE_REF_PREFIX, StoreRef};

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
