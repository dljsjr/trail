use std::collections::BTreeMap;

use trail_layout::Tips;

use crate::{FileEntry, Hash};

/// What a write in progress will leave on disk: the tips it shows and the
/// hash of each file's new bytes, by path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteIntent {
    pub tips: Tips,
    pub files: BTreeMap<String, Hash>,
}

/// `files` is by path relative to the task directory, with `/`
/// between components.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub tips: Tips,
    pub intent: Option<WriteIntent>,
    pub files: BTreeMap<String, FileEntry>,
}
