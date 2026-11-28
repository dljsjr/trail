use proptest::prelude::*;
use trail_prolly::{ChunkName, Entry, Error, Log};

use super::{indexed_records, record};

#[test]
fn reading_a_canonical_log_preserves_future_records_verbatim() {
    let first = record(1, 81, 0);
    let second = record(2, 79, 70_000);
    let built = Log::build(vec![first.clone(), second.clone()]).unwrap();

    let read = Log::read(built.entries()).unwrap();

    assert_eq!(read.records(), [first, second]);
    assert_eq!(read.entries(), built.entries());
}

#[test]
fn reading_a_canonical_indexed_log_returns_its_records_and_tree() {
    let built = Log::build(indexed_records().to_vec()).unwrap();
    assert!(matches!(built.entries()[0], Entry::Index { .. }));

    let read = Log::read(built.entries()).unwrap();

    assert!(read.records() == built.records());
    assert!(read.entries() == built.entries());
}

#[test]
fn a_chunk_requires_a_line_feed_after_its_last_record() {
    let record = record(1, 81, 0);
    let entries = [Entry::Chunk {
        name: ChunkName::new(record.lamport(), record.id()),
        bytes: record.as_bytes().to_owned(),
    }];

    assert!(matches!(
        Log::read(&entries),
        Err(Error::MissingLineFeed(_)),
    ));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    #[test]
    fn rejects_noncanonical_chunks_and_index_arrangements(salt in any::<u16>()) {
        let first = record(1, salt, 65_536);
        let second = record(2, salt, 0);
        let built = Log::build(vec![first.clone(), second.clone()]).unwrap();
        let entries = built.entries();
        let extra_name = ChunkName::new(3, first.id());

        let joined = vec![Entry::Chunk {
            name: entries[0].name().clone(),
            bytes: [first.as_bytes(), b"\n", second.as_bytes(), b"\n"].concat(),
        }];
        let mut renamed = entries.to_vec();
        let Entry::Chunk { name, .. } = &mut renamed[1] else {
            unreachable!();
        };
        *name = extra_name.clone();
        let reversed = entries.iter().rev().cloned().collect();
        let repeated = [entries, &entries[1..]].concat();
        let too_deep = vec![Entry::Index {
            name: entries[0].name().clone(),
            entries: entries.to_vec(),
        }];
        let mixed = [entries, &[Entry::Index { name: extra_name, entries: vec![] }]].concat();

        for (variant, altered) in [
            ("joined", joined),
            ("renamed", renamed),
            ("reversed", reversed),
            ("repeated", repeated),
            ("extra depth", too_deep),
            ("extra empty directory", mixed),
        ] {
            prop_assert!(
                matches!(Log::read(&altered), Err(Error::NonCanonical)),
                "accepted {variant}"
            );
        }
    }
}
