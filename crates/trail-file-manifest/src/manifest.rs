use std::collections::BTreeMap;

use trail_id::EntityId;
use trail_layout::Tips;

use crate::{FileEntry, Hash, TaskPath};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// The tips that `files` show.
    pub tips: Tips,
    /// The files that a write in progress is about to leave. After an
    /// interrupted write a file holds this or what `files` records.
    pub intended: BTreeMap<TaskPath, Intended>,
    pub files: BTreeMap<TaskPath, FileEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Intended {
    pub entity: EntityId,
    pub hash: Hash,
}
