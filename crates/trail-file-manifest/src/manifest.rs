use std::collections::BTreeMap;

use trail_held_reason::Diagnostic;
use trail_id::EntityId;

use crate::{FileEntry, Hash};

/// The tips of the entity refs that task files show, as the backend
/// prints them. `None` means the ref does not exist.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Tips {
    pub identities: Option<String>,
    pub tasks: Option<String>,
    pub projects: Option<String>,
}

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
    pub pinned: BTreeMap<String, Pinned>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pinned {
    pub entity: EntityId,
    /// The tips this file still shows. `None` means Trail never recorded the file.
    pub base: Option<FileBase>,
    pub state: PinState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileBase {
    pub written: Tips,
    pub interrupted: Option<Tips>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinState {
    /// The file changed after it was checked. The next hand-edit import checks it again.
    PendingCheck,
    Held(Held),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub hash: Hash,
    pub reason: Diagnostic,
}
