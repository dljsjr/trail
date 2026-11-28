use trail_backend::{BLOB_MODE, Backend, Commit, Entry, Swap, TREE_MODE};
use trail_backend_mem::Mem;
use trail_id::EntityId;
use trail_layout::{StoreRef, entity_path};
use trail_op::{EntityType, Record};
use trail_prolly::ChunkName;
use trail_store::{Error, Store};
use trail_testkit::Fixture;

use crate::{GOOD_CONFIG, META, open_git, raw_ref};

const TASKS: StoreRef = StoreRef::Entity(EntityType::Task);

fn stored<B: Backend>(backend: B, path: &[&str], mode: u16, chunk: Option<&Record>) -> Store<B> {
    raw_ref(
        &backend,
        StoreRef::Config,
        GOOD_CONFIG,
        BLOB_MODE,
        false,
        vec![],
    );
    {
        let lock = backend.lock(|_| {}).unwrap();
        let entries = chunk.map(|record| {
            let mut bytes = record.as_bytes().to_vec();
            bytes.push(b'\n');
            let id = backend.write_blob(&lock, &bytes).unwrap();
            let name = ChunkName::new(record.lamport(), record.id())
                .as_str()
                .as_bytes()
                .to_vec();
            Entry { name, id, mode }
        });
        let mut tree = backend
            .write_tree(&lock, entries.into_iter().collect())
            .unwrap();
        for name in path.iter().rev() {
            tree = backend
                .write_tree(
                    &lock,
                    vec![Entry {
                        name: name.as_bytes().to_vec(),
                        id: tree,
                        mode: TREE_MODE,
                    }],
                )
                .unwrap();
        }
        let commit = backend
            .write_commit(
                &lock,
                Commit {
                    tree,
                    parents: vec![],
                },
                &META,
            )
            .unwrap();
        assert_eq!(
            backend
                .compare_and_swap(&lock, TASKS, None, commit)
                .unwrap(),
            Swap::Moved
        );
    }
    Store::open(backend).unwrap()
}

fn future() -> Record {
    Record::parse(br#"{"lamport":1,"op":"create","payload":{},"type":"future","v":2}"#).unwrap()
}

fn reads_unknown_type<B: Backend>(backend: B) {
    let record = future();
    let ty = record.entity_type().parse().unwrap();
    let id = record.entity();
    let path = entity_path(&ty, id);
    let store = stored(
        backend,
        &path.each_ref().map(String::as_str),
        BLOB_MODE,
        Some(&record),
    );
    let snap = store.snapshot(EntityType::Task).unwrap();
    let logs = snap.logs().unwrap();
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].entity, id);
    assert_eq!(logs[0].entity_type, ty);
    assert_eq!(logs[0].records, [record]);
}

fn refuses_invalid_tree<B: Backend>(fresh: impl Fn() -> B) {
    let record = future();
    let id: EntityId = "0000000000000000000000000000000000000000000000000000"
        .parse()
        .unwrap();
    let id_text = record.entity().to_string();
    let (first, second) = (&id_text[..1], &id_text[1..2]);
    let other = id.to_string();
    let cases: &[(&[&str], &str)] = &[
        (&[], "tree mode"),
        (&["future"], "tree mode"),
        (&["future", first], "tree mode"),
        (&["future", first, second], "tree mode"),
        (&["future", "bad", second, &id_text], "layout"),
        (&["not-a-type", first, second, &id_text], "layout"),
        (&["future", "0", "0", &other], "record placement"),
        (&["project", first, second, &id_text], "layout"),
        (&["task", first, second, &id_text], "record placement"),
        (&["future", first, second, &id_text], "chunk mode"),
        (&["future", first, second], "empty"),
        (&["future", first, second, &id_text], "prolly"),
    ];
    for &(path, expected) in cases {
        let mode = if expected == "chunk mode" {
            0o100755
        } else {
            BLOB_MODE
        };
        let chunk = (!matches!(expected, "empty" | "prolly")).then_some(&record);
        let store = stored(fresh(), path, mode, chunk);
        let err = store
            .snapshot(EntityType::Task)
            .and_then(|snap| snap.logs())
            .unwrap_err();
        let actual = match &err {
            Error::TreeMode { .. } => "tree mode",
            Error::Layout { .. } => "layout",
            Error::EmptyTree(_) => "empty",
            Error::InvalidLog { source, .. } => match source.as_ref() {
                Error::WrongRecord(_) => "record placement",
                Error::TreeMode { .. } => "chunk mode",
                Error::Prolly(_) => "prolly",
                _ => panic!("unexpected log error for {path:?}: {err:?}"),
            },
            _ => panic!("unexpected tree error for {path:?}: {err:?}"),
        };
        assert_eq!(actual, expected, "{path:?}: {err:?}");
    }
}

#[test]
fn mem_reads_unknown_types_without_reencoding() {
    reads_unknown_type(Mem::default());
}

#[test]
fn git_reads_unknown_types_without_reencoding() {
    let fixture = Fixture::new();
    reads_unknown_type(open_git(&fixture.bare_repo("future")));
}

#[test]
fn mem_refuses_invalid_entity_trees() {
    refuses_invalid_tree(Mem::default);
}

#[test]
fn git_refuses_invalid_entity_trees() {
    use std::cell::Cell;
    let fixture = Fixture::new();
    let count = Cell::new(0);
    refuses_invalid_tree(|| {
        let i = count.get();
        count.set(i + 1);
        open_git(&fixture.bare_repo(&format!("bad-tree-{i}")))
    });
}
