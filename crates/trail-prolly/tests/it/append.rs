use std::sync::LazyLock;

use proptest::prelude::*;
use trail_op::Record;
use trail_prolly::{Append, ChunkName, Entry, Error, Log, Tail, append};

use super::record;

#[test]
fn the_first_append_writes_the_chunk_directly_under_the_root() {
    let first = record(1, 1, 0);

    assert_eq!(
        append(None, &first).unwrap(),
        Append {
            path: vec![ChunkName::new(first.lamport(), first.id())],
            bytes: [first.as_bytes(), b"\n"].concat(),
            graft_root_under: None,
        }
    );
}

#[test]
fn appending_to_an_open_chunk_replaces_only_that_chunk() {
    let first = record(1, 1, 0);
    let second = record(2, 2, 0);
    let before = Log::build(vec![first.clone()]).unwrap();
    let [Entry::Chunk { name, bytes }] = before.entries() else {
        unreachable!();
    };
    let tail = Tail::read(vec![vec![name.clone()]], bytes.clone()).unwrap();

    assert_eq!(
        append(Some(&tail), &second).unwrap(),
        Append {
            path: vec![name.clone()],
            bytes: [first.as_bytes(), b"\n", second.as_bytes(), b"\n"].concat(),
            graft_root_under: None,
        }
    );
}

#[test]
fn appending_after_a_closed_chunk_keeps_the_old_blob() {
    let first = record(1, 1, 65_536);
    let second = record(2, 2, 0);
    let before = Log::build(vec![first]).unwrap();
    let [Entry::Chunk { name, bytes }] = before.entries() else {
        unreachable!();
    };
    let tail = Tail::read(vec![vec![name.clone()]], bytes.clone()).unwrap();

    assert_eq!(
        append(Some(&tail), &second).unwrap(),
        Append {
            path: vec![ChunkName::new(second.lamport(), second.id())],
            bytes: [second.as_bytes(), b"\n"].concat(),
            graft_root_under: None,
        }
    );
}

#[test]
fn an_append_cannot_insert_a_record_before_or_at_the_tip() {
    let first = record(2, 1, 0);
    let before = Log::build(vec![first.clone()]).unwrap();
    let (spine, last) = right_spine(before.entries());
    let tail = Tail::read(spine, last.to_owned()).unwrap();

    for out_of_order in [first, record(1, 1, 0)] {
        assert!(matches!(
            append(Some(&tail), &out_of_order),
            Err(Error::OutOfOrder(_))
        ));
    }
}

#[test]
fn tail_read_rejects_a_spine_that_cannot_be_canonical() {
    let tip = record(300, 1, 0);
    let name = ChunkName::new(tip.lamport(), tip.id());
    let before = ChunkName::new(200, tip.id());
    let earlier = ChunkName::new(150, tip.id());
    let bytes = [tip.as_bytes(), b"\n"].concat();
    let overfull = (1..=129)
        .map(|i| ChunkName::new(i, tip.id()))
        .chain([name.clone()])
        .collect();
    let candidates = [
        vec![],
        vec![vec![]],
        vec![vec![name.clone(), before.clone(), name.clone()]],
        vec![overfull],
        vec![vec![name.clone()], vec![name.clone()]],
        vec![vec![earlier, before], vec![name]],
    ];

    for spine in candidates {
        assert!(matches!(
            Tail::read(spine, bytes.clone()),
            Err(Error::InvalidSpine)
        ));
    }
}

static LARGE_RECORDS: LazyLock<Vec<Record>> =
    LazyLock::new(|| (1..=130).map(|i| record(i, 1, 65_536)).collect());

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    #[test]
    fn append_edits_write_one_blob_and_one_tree_per_level(
        count in 1..130usize,
        salt in any::<u16>(),
        finish_last_chunk in any::<bool>(),
    ) {
        static GROUP_ENDS: LazyLock<(usize, usize)> = LazyLock::new(|| {
            let log = Log::build(LARGE_RECORDS.clone()).unwrap();
            let [Entry::Index { entries: first, .. }, Entry::Index { entries: second, .. }, ..] = log.entries() else {
                panic!("130 large records must produce index nodes")
            };
            (first.len(), first.len() + second.len())
        });
        let (first_end, second_end) = *GROUP_ENDS;

        for (count, closed) in [(first_end, true), (second_end, true), (count, finish_last_chunk)] {
            let mut before = LARGE_RECORDS[..count].to_vec();
            if !closed {
                before.push(record(count as u64 + 1, salt, 0));
            }
            let next = record(before.len() as u64 + 1, salt, 0);
            let old = Log::build(before.clone()).unwrap();
            before.push(next.clone());
            let expected = Log::build(before).unwrap();
            let (spine, last) = right_spine(old.entries());
            let tail = Tail::read(spine, last.to_owned()).unwrap();

            let edit = append(Some(&tail), &next).unwrap();

            let mut actual = old.entries().to_vec();
            if let Some(name) = edit.graft_root_under {
                actual = vec![Entry::Index { name, entries: actual }];
            }
            let written = write_one_blob(&mut actual, &edit.path, edit.bytes);
            let (expected_spine, _) = right_spine(expected.entries());
            prop_assert_eq!(written, expected_spine.len());
            prop_assert!(actual == expected.entries(), "append differs from rebuild at chunk {count}");
        }
    }
}

fn right_spine(mut entries: &[Entry]) -> (Vec<Vec<ChunkName>>, &[u8]) {
    let mut spine = Vec::new();
    loop {
        spine.push(entries.iter().map(|entry| entry.name().clone()).collect());
        match entries.last().unwrap() {
            Entry::Chunk { bytes, .. } => return (spine, bytes),
            Entry::Index {
                entries: children, ..
            } => entries = children,
        }
    }
}

fn write_one_blob(entries: &mut Vec<Entry>, path: &[ChunkName], bytes: Vec<u8>) -> usize {
    let (name, rest) = path.split_first().unwrap();
    if rest.is_empty() {
        if entries.last().is_some_and(|entry| entry.name() == name) {
            entries.pop();
        }
        entries.push(Entry::Chunk {
            name: name.clone(),
            bytes,
        });
        return 1;
    }

    if entries.last().is_none_or(|entry| entry.name() != name) {
        entries.push(Entry::Index {
            name: name.clone(),
            entries: Vec::new(),
        });
    }
    let Entry::Index {
        entries: children, ..
    } = entries.last_mut().unwrap()
    else {
        panic!("edit inserted a directory over a chunk");
    };
    1 + write_one_blob(children, rest, bytes)
}
