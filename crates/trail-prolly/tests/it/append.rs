use std::sync::LazyLock;

use hegel::{TestCase, generators as gs};
use trail_op::Record;
use trail_prolly::{Append, ChunkName, ChunkWrite, Entry, Error, Log, Tail, append};

use super::record;

fn append_one(tail: Option<Tail>, record: &Record) -> Result<Append, Error> {
    append(tail, std::slice::from_ref(record))
}

#[test]
fn the_first_append_writes_the_chunk_directly_under_the_root() {
    let first = record(1, 1, 0);

    assert_eq!(
        append_one(None, &first).unwrap(),
        Append {
            chunks: vec![ChunkWrite {
                parents: Vec::new(),
                name: ChunkName::new(first.lamport(), first.id()),
                bytes: [first.as_bytes(), b"\n"].concat(),
            }],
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
        append_one(Some(tail), &second).unwrap(),
        Append {
            chunks: vec![ChunkWrite {
                parents: Vec::new(),
                name: name.clone(),
                bytes: [first.as_bytes(), b"\n", second.as_bytes(), b"\n"].concat(),
            }],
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
        append_one(Some(tail), &second).unwrap(),
        Append {
            chunks: vec![ChunkWrite {
                parents: Vec::new(),
                name: ChunkName::new(second.lamport(), second.id()),
                bytes: [second.as_bytes(), b"\n"].concat(),
            }],
            graft_root_under: None,
        }
    );
}

#[test]
fn an_append_cannot_insert_a_record_before_or_at_the_tip() {
    let first = record(2, 1, 0);
    let before = Log::build(vec![first.clone()]).unwrap();
    for out_of_order in [first, record(1, 1, 0)] {
        let (spine, last) = right_spine(before.entries());
        let tail = Tail::read(spine, last.to_owned()).unwrap();
        assert!(matches!(
            append_one(Some(tail), &out_of_order),
            Err(Error::OutOfOrder(_))
        ));
    }
}

#[test]
fn tail_read_rejects_a_blob_that_should_have_been_two_chunks() {
    let first = record(1, 1, 65_536);
    let second = record(2, 2, 0);
    let name = ChunkName::new(first.lamport(), first.id());
    let bytes = [first.as_bytes(), b"\n", second.as_bytes(), b"\n"].concat();

    assert!(matches!(
        Tail::read(vec![vec![name]], bytes),
        Err(Error::NonCanonical)
    ));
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

#[test]
fn incremental_append_matches_rechunking_at_draw_sensitive_sizes() {
    // At 8,193 bytes the threshold is 74,898: the first fixture draws
    // 119,626 (closes at 8,194), the second 53,689 (closes at 8,193).
    let barely_open = record(1, 47_562, 8_027);
    let barely_closed = record(1, 37_176, 8_027);
    assert_eq!(barely_open.as_bytes().len() + 1, 8_193);
    assert_eq!(barely_closed.as_bytes().len() + 1, 8_193);

    let middle: Vec<_> = (2..20)
        .map(|n| record(n, 1, 2_000 + n as usize * 211))
        .collect();
    for first in [barely_open, barely_closed] {
        let records = [
            vec![first],
            middle.clone(),
            vec![record(20, 1, 65_536), record(21, 1, 0)],
        ]
        .concat();
        for batch_size in [1, 3] {
            let batches = std::iter::once(&records[..1]).chain(records[1..].chunks(batch_size));
            let mut entries = Vec::new();
            let mut end = 0;
            for batch in batches {
                let tail = (!entries.is_empty()).then(|| {
                    let (spine, last) = right_spine(&entries);
                    Tail::read(spine, last.to_owned()).unwrap()
                });
                let edit = append(tail, batch).unwrap();
                apply(&mut entries, edit);
                end += batch.len();
                let expected = Log::build(records[..end].to_vec()).unwrap();
                assert!(
                    entries == expected.entries(),
                    "batch size {batch_size} differs from rebuild at {end} records"
                );
            }
        }
    }
}

#[test]
fn node_completion_uses_the_exact_number_of_children() {
    // At 32 children the threshold is zero; at 33 it is 44,739,242.
    // The 32nd child draws 32,621,441 and the 33rd draws 5,750,796.
    for (count, salt, closed) in [(32, 49, false), (33, 70, true)] {
        let mut prefix = LARGE_RECORDS[..count - 1].to_vec();
        prefix.push(record(count as u64, salt, 65_536));
        let before = Log::build(prefix.clone()).unwrap();
        let (spine, last) = right_spine(before.entries());
        assert_eq!(spine.len(), 1);
        let tail = Tail::read(spine, last.to_owned()).unwrap();
        let next = record(count as u64 + 1, 1, 0);

        let edit = append_one(Some(tail), &next).unwrap();

        assert_eq!(edit.graft_root_under.is_some(), closed);
        let mut actual = before.entries().to_vec();
        apply(&mut actual, edit);
        prefix.push(next);
        assert!(actual == Log::build(prefix).unwrap().entries());
    }
}

static LARGE_RECORDS: LazyLock<Vec<Record>> =
    LazyLock::new(|| (1..=130).map(|i| record(i, 1, 65_536)).collect());

static GROUP_ENDS: LazyLock<(usize, usize)> = LazyLock::new(|| {
    let log = Log::build(LARGE_RECORDS.clone()).unwrap();
    let [
        Entry::Index { entries: first, .. },
        Entry::Index {
            entries: second, ..
        },
        ..,
    ] = log.entries()
    else {
        panic!("130 large records must produce index nodes")
    };
    (first.len(), first.len() + second.len())
});

#[test]
fn a_batch_spanning_root_growth_matches_three_single_appends_and_rebuild() {
    let at = GROUP_ENDS.0 - 1;
    let before = &LARGE_RECORDS[..at];
    let batch = [
        LARGE_RECORDS[at].clone(),
        record(at as u64 + 2, 1, 0),
        record(at as u64 + 3, 1, 0),
    ];
    let old = Log::build(before.to_vec()).unwrap();
    let expected = Log::build([before, &batch].concat()).unwrap();
    let (spine, last) = right_spine(old.entries());
    let tail = Tail::read(spine, last.to_owned()).unwrap();

    let edit = append(Some(tail), &batch).unwrap();

    assert_eq!(edit.chunks.len(), 2);
    assert_eq!(
        edit.graft_root_under,
        Some(vec![old.entries()[0].name().clone()])
    );
    let mut batched = old.entries().to_vec();
    apply(&mut batched, edit);
    let mut sequential = old.entries().to_vec();
    for record in &batch {
        let (spine, last) = right_spine(&sequential);
        let tail = Tail::read(spine, last.to_owned()).unwrap();
        apply(&mut sequential, append_one(Some(tail), record).unwrap());
    }
    assert!(batched == sequential);
    assert!(batched == expected.entries());

    let initial = append(None, &[before, &batch].concat()).unwrap();
    assert!(initial.graft_root_under.is_none());
    let mut from_empty = Vec::new();
    apply(&mut from_empty, initial);
    assert!(from_empty == expected.entries());
}

#[test]
fn an_empty_batch_is_rejected() {
    assert!(matches!(append(None, &[]), Err(Error::EmptyAppend)));
}

#[test]
fn an_append_batch_must_be_strictly_ordered() {
    let first = record(2, 1, 0);
    let earlier = record(1, 1, 0);

    for records in [[first.clone(), earlier], [first.clone(), first.clone()]] {
        assert!(
            matches!(append(None, &records), Err(Error::OutOfOrder(id)) if id == records[1].id())
        );
    }
}

#[hegel::test(test_cases = 12)]
fn append_edits_write_one_blob_and_one_tree_per_level(tc: TestCase) {
    let count = tc.draw(gs::integers::<usize>().min_value(1).max_value(129));
    let salt = tc.draw(gs::integers::<u16>());
    let finish_last_chunk = tc.draw(gs::booleans());
    let (first_end, second_end) = *GROUP_ENDS;

    for (count, closed) in [
        (first_end, true),
        (second_end, true),
        (count, finish_last_chunk),
    ] {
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

        let edit = append_one(Some(tail), &next).unwrap();
        assert_eq!(edit.chunks.len(), 1);

        let mut actual = old.entries().to_vec();
        let written = apply(&mut actual, edit);
        let (expected_spine, _) = right_spine(expected.entries());
        assert_eq!(written, expected_spine.len());
        assert!(
            actual == expected.entries(),
            "append differs from rebuild at chunk {count}"
        );
    }
}

fn apply(entries: &mut Vec<Entry>, edit: Append) -> usize {
    if let Some(path) = edit.graft_root_under {
        for name in path.into_iter().rev() {
            *entries = vec![Entry::Index {
                name,
                entries: std::mem::take(entries),
            }];
        }
    }
    edit.chunks
        .into_iter()
        .map(|chunk| write_one_blob(entries, &chunk.parents, chunk.name, chunk.bytes))
        .sum()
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

fn write_one_blob(
    entries: &mut Vec<Entry>,
    parents: &[ChunkName],
    name: ChunkName,
    bytes: Vec<u8>,
) -> usize {
    let Some((parent, rest)) = parents.split_first() else {
        if entries.last().is_some_and(|entry| entry.name() == &name) {
            entries.pop();
        }
        entries.push(Entry::Chunk { name, bytes });
        return 1;
    };

    if entries.last().is_none_or(|entry| entry.name() != parent) {
        entries.push(Entry::Index {
            name: parent.clone(),
            entries: Vec::new(),
        });
    }
    let Entry::Index {
        entries: children, ..
    } = entries.last_mut().unwrap()
    else {
        panic!("edit inserted a directory over a chunk");
    };
    1 + write_one_blob(children, rest, name, bytes)
}
