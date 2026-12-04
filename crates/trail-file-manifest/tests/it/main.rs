// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(clippy::unwrap_used)]

mod codec;
mod entry;
mod file;

use trail_file_manifest::{FileEntry, Hash, Intended, Manifest, TaskPath};
use trail_id::EntityId;

fn id(prefix: &str) -> EntityId {
    format!("{prefix:0<52}").parse().unwrap()
}

fn hash(content: &str) -> Hash {
    Hash::of(content.as_bytes())
}

fn path(text: &str) -> TaskPath {
    text.parse().unwrap()
}

fn intended(entity: &str, content: &str) -> Intended {
    Intended {
        entity: id(entity),
        hash: hash(content),
    }
}

fn entry(entity: &str, content: &[u8]) -> FileEntry {
    FileEntry {
        entity: id(entity),
        hash: Hash::of(content),
        size: content.len() as u64,
        mtime_ns: 1_795_737_600_123_456_789,
        racy: false,
    }
}

fn manifest() -> Manifest {
    Manifest {
        tip: [0xaa; 20].into(),
        intended: [(path("APP/APP-abcd.md"), intended("a", "new"))].into(),
        files: [
            (path("APP/APP-abcd.md"), entry("a", b"old")),
            (
                path("APP/PROJECT.md"),
                FileEntry {
                    racy: true,
                    ..entry("b", b"project")
                },
            ),
        ]
        .into(),
    }
}
