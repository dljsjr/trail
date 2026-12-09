// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(clippy::panic, clippy::unreachable, clippy::unwrap_used)]

mod append;
mod messages;
mod names;
mod read;

use std::sync::LazyLock;

use hegel::{TestCase, generators as gs};
use trail_op::Record;
use trail_prolly::{ChunkName, Entry, Log};

fn record(lamport: u64, salt: u16, body_bytes: usize) -> Record {
    let bytes = format!(
        r#"{{"entity":"0000000000000000000000000000000000000000000000000000","lamport":{lamport},"op":"set_body","payload":{{"body":"{}-{salt}"}},"source":"merge","ts":0,"type":"task","v":1}}"#,
        "x".repeat(body_bytes)
    );
    Record::parse(bytes.as_bytes()).unwrap()
}

#[test]
fn a_single_chunk_contains_verbatim_json_lines() {
    let first = record(1, 1, 0);
    let second = record(2, 2, 0);
    let log = Log::build(vec![first.clone(), second.clone()]).unwrap();

    let expected = [first.as_bytes(), b"\n", second.as_bytes(), b"\n"].concat();
    assert_eq!(
        log.entries(),
        [Entry::Chunk {
            name: ChunkName::new(first.lamport(), first.id()),
            bytes: expected,
        }]
    );
    assert_eq!(log.records(), [first, second]);
}

#[test]
fn a_chunk_can_overshoot_the_maximum_but_does_not_split_a_record() {
    let overhead = record(1, 1, 0).as_bytes().len() + 1;
    let first = record(1, 1, 8_191 - overhead);
    let large = record(2, 2, 70_000);
    let tail = record(3, 3, 0);
    let log = Log::build(vec![first.clone(), large.clone(), tail.clone()]).unwrap();

    assert_eq!(
        log.entries(),
        [
            Entry::Chunk {
                name: ChunkName::new(first.lamport(), first.id()),
                bytes: [first.as_bytes(), b"\n", large.as_bytes(), b"\n"].concat(),
            },
            Entry::Chunk {
                name: ChunkName::new(tail.lamport(), tail.id()),
                bytes: [tail.as_bytes(), b"\n"].concat(),
            },
        ]
    );
}

const WIDE_COUNT: u16 = 154;

fn indexed_records() -> &'static [Record] {
    static RECORDS: LazyLock<Vec<Record>> = LazyLock::new(|| {
        (0..WIDE_COUNT)
            .map(|i| record(u64::from(i / 2) + 1, i, if i < 24 { 4_096 } else { 65_536 }))
            .collect()
    });
    &RECORDS
}

#[hegel::test(test_cases = 12)]
fn input_order_and_duplicates_do_not_change_blobs_or_index_nodes(tc: TestCase) {
    let count = usize::from(WIDE_COUNT);
    let order = tc.draw(
        gs::vecs(gs::integers::<u32>())
            .min_size(count)
            .max_size(count),
    );
    let records = indexed_records();
    let mut permuted: Vec<_> = records.iter().cloned().zip(order).collect();
    permuted.sort_unstable_by_key(|(_, key)| *key);
    let mut permuted: Vec<_> = permuted.into_iter().map(|(record, _)| record).collect();
    permuted.push(records[0].clone());

    let first = Log::build(records.to_vec()).unwrap();
    let second = Log::build(permuted).unwrap();

    let Entry::Index {
        entries: children, ..
    } = &first.entries()[0]
    else {
        panic!("fixture did not build index nodes");
    };
    let Entry::Chunk { bytes, .. } = &children[0] else {
        panic!("fixture has more than one index level");
    };
    assert!(
        (8_192..65_536).contains(&bytes.len()),
        "fixture did not use the draw to cut a chunk"
    );
    assert!(first.entries() == second.entries());
    let in_order = first
        .records()
        .windows(2)
        .all(|pair| (pair[0].lamport(), pair[0].id()) < (pair[1].lamport(), pair[1].id()));
    assert!(in_order);
}

#[test]
fn records_given_in_any_order_make_the_same_log() {
    let ordered = [record(1, 1, 0), record(2, 2, 0), record(2, 3, 0)];
    let mut given = ordered.to_vec();
    given.sort_by_key(|record| (record.lamport(), record.id()));
    let expected = Log::build(given.clone()).unwrap();
    given.reverse();

    let log = Log::build(given).unwrap();

    assert_eq!(log.records(), expected.records());
    assert_eq!(log.entries(), expected.entries());
}
