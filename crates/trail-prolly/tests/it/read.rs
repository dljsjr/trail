use hegel::{TestCase, generators as gs};
use trail_prolly::{ChunkName, Entry, Error, Log};

use super::{indexed_records, record};

#[test]
fn reading_a_canonical_log_preserves_future_records_verbatim() {
    let first = record(1, 81, 0);
    let second = record(2, 79, 70_000);
    let built = Log::build(vec![first.clone(), second.clone()]).unwrap();

    let read = Log::read(built.entries()).unwrap();

    assert_eq!(read.into_vec(), [first, second]);
}

#[test]
fn reading_a_canonical_indexed_log_returns_its_ordered_records() {
    let built = Log::build(indexed_records().to_vec()).unwrap();
    assert!(matches!(built.entries()[0], Entry::Index { .. }));

    let read = Log::read(built.entries()).unwrap();

    assert!(read.iter().eq(built.records()));
}

#[test]
fn a_chunk_does_not_prove_order_when_its_records_are_reversed_or_repeated() {
    let mut records = [record(3, 1, 0), record(3, 2, 0)];
    records.sort_by_key(trail_op::Record::log_order);
    let [first, second] = &records;
    for [a, b] in [[second, first], [first, first]] {
        let entries = [Entry::Chunk {
            name: ChunkName::new(a.lamport(), a.id()),
            bytes: [a.as_bytes(), b"\n", b.as_bytes(), b"\n"].concat(),
        }];

        assert!(matches!(Log::read(&entries), Err(Error::NonCanonical)));
    }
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

#[hegel::test(test_cases = 16)]
fn rejects_noncanonical_chunks_and_index_arrangements(tc: TestCase) {
    let salt = tc.draw(gs::integers::<u16>());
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
    let mixed = [
        entries,
        &[Entry::Index {
            name: extra_name,
            entries: vec![],
        }],
    ]
    .concat();

    for (variant, altered) in [
        ("joined", joined),
        ("renamed", renamed),
        ("reversed", reversed),
        ("repeated", repeated),
        ("extra depth", too_deep),
        ("extra empty directory", mixed),
    ] {
        assert!(
            matches!(Log::read(&altered), Err(Error::NonCanonical)),
            "accepted {variant}"
        );
    }
}
