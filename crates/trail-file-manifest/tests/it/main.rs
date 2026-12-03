mod codec;
mod entry;
mod file;

use trail_file_manifest::{FileEntry, Hash, Manifest, Tips, WriteIntent};
use trail_id::EntityId;

fn id(prefix: &str) -> EntityId {
    format!("{prefix:0<52}").parse().unwrap()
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
        tips: Tips {
            identities: Some("d".repeat(40)),
            tasks: Some("a".repeat(40)),
            projects: None,
        },
        intent: Some(WriteIntent {
            tips: Tips {
                identities: None,
                tasks: Some("b".repeat(40)),
                projects: Some("c".repeat(40)),
            },
            files: [("APP/APP-abcd.md".to_owned(), Hash::of(b"new"))].into(),
        }),
        pinned: Default::default(),
        files: [
            ("APP/APP-abcd.md".to_owned(), entry("a", b"old")),
            (
                "APP/PROJECT.md".to_owned(),
                FileEntry {
                    racy: true,
                    ..entry("b", b"project")
                },
            ),
        ]
        .into(),
    }
}
