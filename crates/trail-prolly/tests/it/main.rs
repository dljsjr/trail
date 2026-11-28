mod append;
mod read;

use std::sync::LazyLock;

use proptest::prelude::*;
use trail_op::Record;
use trail_prolly::{ChunkName, Entry, Log};

fn record(lamport: u64, salt: u16, body_bytes: usize) -> Record {
    let bytes = format!(
        r#"{{"entity":"0000000000000000000000000000000000000000000000000000","lamport":{lamport},"op":"future_op","payload":{{"body":"{}","salt":{salt}}},"type":"task","v":2}}"#,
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

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    #[test]
    fn input_order_and_duplicates_do_not_change_blobs_or_index_nodes(
        order in prop::collection::vec(any::<u32>(), 130),
    ) {
        static RECORDS: LazyLock<Vec<Record>> = LazyLock::new(|| {
            (0..130u16).map(|i| record(u64::from(i / 2) + 1, i, 65_536)).collect()
        });
        let mut permuted: Vec<_> = RECORDS.iter().cloned().zip(order).collect();
        permuted.sort_unstable_by_key(|(_, key)| *key);
        let mut permuted: Vec<_> = permuted.into_iter().map(|(record, _)| record).collect();
        permuted.push(RECORDS[0].clone());

        let first = Log::build(RECORDS.clone()).unwrap();
        let second = Log::build(permuted).unwrap();

        prop_assert!(matches!(first.entries()[0], Entry::Index { .. }), "fixture did not build index nodes");
        prop_assert!(first.entries() == second.entries());
        let in_order = first.records().windows(2).all(|pair| {
            (pair[0].lamport(), pair[0].id()) < (pair[1].lamport(), pair[1].id())
        });
        prop_assert!(in_order);
    }
}
