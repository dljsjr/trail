use trail_object_id::ObjectId;

use crate::Error;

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

/// The tree and committer time read from one source commit.
#[derive(Debug)]
pub struct CommitSnapshot {
    pub tree: ObjectId,
    pub committer_seconds: Result<i64, Error>,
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
