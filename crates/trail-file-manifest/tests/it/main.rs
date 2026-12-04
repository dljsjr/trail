mod codec;
mod entry;
mod file;

use trail_file_manifest::{FileEntry, Hash, Manifest, WriteIntent};
use trail_id::EntityId;
use trail_layout::Tips;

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
            identities: Some([0xdd; 20].into()),
            tasks: Some([0xaa; 20].into()),
            projects: None,
        },
        intent: Some(WriteIntent {
            tips: Tips {
                identities: None,
                tasks: Some([0xbb; 20].into()),
                projects: Some([0xcc; 20].into()),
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
