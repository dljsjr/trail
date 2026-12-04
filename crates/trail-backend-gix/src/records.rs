use std::collections::BTreeMap;

use trail_layout::{STORE_REF_PREFIX, StoreRef};
use trail_object_id::ObjectId;

pub const BLOB_MODE: u16 = 0o100644;
pub const TREE_MODE: u16 = 0o040000;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Entry {
    pub name: Vec<u8>,
    pub mode: u16,
    pub id: ObjectId,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Commit {
    pub tree: ObjectId,
    pub parents: Vec<ObjectId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CommitMeta<'a> {
    pub name: &'a str,
    pub email: &'a str,
    pub seconds: i64,
    pub message: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Swap {
    Moved,
    Stale { actual: Option<ObjectId> },
}

#[derive(Debug)]
pub struct TrackingTips(BTreeMap<Vec<u8>, ObjectId>);

impl TrackingTips {
    pub fn tip(&self, name: StoreRef) -> Option<ObjectId> {
        let suffix = name.as_str().strip_prefix(STORE_REF_PREFIX).unwrap();
        self.0.get(suffix.as_bytes()).copied()
    }

    pub fn has_non_config_refs(&self) -> bool {
        self.0.len() > usize::from(self.tip(StoreRef::Config).is_some())
    }
}

impl FromIterator<(Vec<u8>, ObjectId)> for TrackingTips {
    fn from_iter<T: IntoIterator<Item = (Vec<u8>, ObjectId)>>(iter: T) -> Self {
        Self(iter.into_iter().collect())
    }
}
