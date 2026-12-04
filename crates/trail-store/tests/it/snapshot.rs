use trail_backend_gix::{BLOB_MODE, Commit, Entry, Git, Swap, TREE_MODE};
use trail_id::EntityId;
use trail_layout::StoreRef;
use trail_op::{EntityType, Record};
use trail_prolly::ChunkName;
use trail_store::{Error, Store};
use trail_testkit::Fixture;

use crate::{GOOD_CONFIG, META, open_git, raw_ref};

const TASKS: StoreRef = StoreRef::Entity(EntityType::Task);

fn stored(backend: Git, path: &[&str], mode: u16, chunk: Option<&Record>) -> Store {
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

fn project() -> Record {
    Record::parse(br#"{"author":"0000000000000000000000000000000000000000000000000000","lamport":1,"nonce":"00000000000000000000000000","op":"create","payload":{"fields":{}},"source":"command","ts":0,"type":"project","v":1}"#).unwrap()
}

fn refuses_invalid_tree(fresh: impl Fn() -> Git) {
    let record = project();
    let id: EntityId = "0000000000000000000000000000000000000000000000000000"
        .parse()
        .unwrap();
    let id_text = record.entity().to_string();
    let (first, second) = (&id_text[..1], &id_text[1..2]);
    let other = id.to_string();
    let cases: &[(&[&str], &str)] = &[
        (&[], "tree mode"),
        (&["task"], "tree mode"),
        (&["task", first], "tree mode"),
        (&["task", first, second], "tree mode"),
        (&["task", "bad", second, &id_text], "layout"),
        (&["not-a-type", first, second, &id_text], "layout"),
        (&["task", "0", "0", &other], "record placement"),
        (&["project", first, second, &id_text], "layout"),
        (&["task", first, second, &id_text], "record placement"),
        (&["task", first, second, &id_text], "chunk mode"),
        (&["task", first, second], "empty"),
        (&["task", first, second, &id_text], "prolly"),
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
fn git_stops_at_a_well_formed_unknown_type_directory() {
    let fixture = Fixture::new();
    let store = stored(
        open_git(&fixture.bare_repo("future")),
        &["future"],
        BLOB_MODE,
        None,
    );

    let Err(error) = store.snapshot(EntityType::Task) else {
        panic!("the unknown type directory must stop the read");
    };
    assert_eq!(
        error.to_string(),
        "Trail data was written by a newer version of Trail"
    );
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
