use trail_backend_gix::{BLOB_MODE, Commit, Entry, Git, Guard, Swap, TREE_MODE};
use trail_layout::entity_path;
use trail_object_id::ObjectId;
use trail_op::{EntityType, OpKind, Record};
use trail_prolly::ChunkName;
use trail_store::{Diff, Error, LogDelta, Store};
use trail_testkit::{Fixture, GixFixture, append_records};

use crate::{
    GOOD_CONFIG, META, open_git,
    transaction::{create, operation},
};

fn stored(backend: Git, path: &[&str], mode: u16, chunk: Option<&Record>) -> Store {
    {
        let lock = backend.lock(|_| {}).unwrap();
        let entries = chunk.map(|record| {
            let mut bytes = record.as_bytes().to_vec();
            bytes.push(b'\n');
            let id = backend.write_blob(&lock, bytes).unwrap();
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
        let mut entries = backend.tree(tree).unwrap();
        entries.push(Entry {
            name: b"config.json".to_vec(),
            mode: BLOB_MODE,
            id: backend.write_blob(&lock, GOOD_CONFIG).unwrap(),
        });
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        let tree = backend.write_tree(&lock, entries).unwrap();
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
            backend.compare_and_swap(&lock, None, commit).unwrap(),
            Swap::Moved
        );
    }
    Store::open(backend).unwrap()
}

fn project() -> Record {
    project_at(0)
}

fn project_at(ts: u64) -> Record {
    Record::parse(format!(r#"{{"author":"0000000000000000000000000000000000000000000000000000","lamport":1,"nonce":"00000000000000000000000000","op":"create","payload":{{"fields":{{}}}},"source":"command","ts":{ts},"type":"project","v":1}}"#).as_bytes()).unwrap()
}

fn refuses_invalid_tree(fresh: impl Fn() -> Git) {
    let record = project();
    let id_text = record.entity().to_string();
    let (first, second) = (&id_text[..1], &id_text[1..2]);
    let cases: &[(&[&str], &str)] = &[
        (&[], "tree mode"),
        (&["task"], "tree mode"),
        (&["task", first], "tree mode"),
        (&["task", first, second], "tree mode"),
        (&["task", "bad", second, &id_text], "layout"),
        (&["not-a-type", first, second, &id_text], "layout"),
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
            .snapshot()
            .and_then(|snap| snap.logs(EntityType::Task))
            .unwrap_err();
        let actual = match &err {
            Error::TreeMode { .. } => "tree mode",
            Error::Layout { .. } => "layout",
            Error::EmptyTree(_) => "empty",
            Error::InvalidLog { source, .. } => match source.as_ref() {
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
fn a_head_cannot_hold_a_newer_type_directory() {
    let fixture = Fixture::new();
    let store = stored(
        open_git(&fixture.bare_repo("future")),
        &["future"],
        BLOB_MODE,
        None,
    );

    let Err(error) = store.head() else {
        panic!("the unknown type directory must stop the read");
    };
    assert_eq!(
        error.to_string(),
        "Trail data was written by a newer version of Trail"
    );
}

#[test]
fn the_delta_lists_only_added_and_changed_locations() {
    let repo = GixFixture::new();
    let store = Store::init(repo.open(), &META, |_| {}).unwrap();
    let mut lock = store.lock(|_| {}).unwrap();
    let mut txn = lock.txn().unwrap();
    let edited = txn
        .append(EntityType::Task, None, vec![create()])
        .unwrap()
        .entity();
    txn.append(EntityType::Task, None, vec![create()]).unwrap();
    txn.commit(&META).unwrap().confirm().unwrap();
    let before = store.head().unwrap().tree();
    let mut txn = lock.txn().unwrap();
    let update = operation(OpKind::SetBody, br#"{"body":"Changed"}"#);
    txn.append(EntityType::Task, Some(edited), vec![update])
        .unwrap();
    let added = txn
        .append(EntityType::Task, None, vec![create()])
        .unwrap()
        .entity();
    txn.commit(&META).unwrap().confirm().unwrap();

    let head = store.head().unwrap();
    let changes = head.changed_since(before).unwrap();
    let mut shown: Vec<_> = changes
        .into_iter()
        .map(|change| {
            assert_eq!(change.ty, EntityType::Task);
            let entity = change.entity();
            assert_eq!(
                change.location.object_id(),
                head.log_location(change.ty, entity)
                    .unwrap()
                    .unwrap()
                    .object_id()
            );
            let log = change.location.read().unwrap();
            assert_eq!(log.entity(), entity);
            (log.entity(), log.records().iter().len())
        })
        .collect();
    shown.sort();
    let mut expected = [(edited, 2), (added, 1)];
    expected.sort();
    assert_eq!(shown, expected);
}

#[test]
fn a_removed_entity_or_directory_changed_config_or_changed_mode_needs_a_full_read() {
    let repo = GixFixture::new();
    let store = Store::init(repo.open(), &META, |_| {}).unwrap();
    let original = project();
    let entity_path = entity_path(EntityType::Project, original.entity());
    let path = entity_path.components();
    append_records(|| repo.open(), &[original]);
    // Each retained sibling keeps one parent nonempty after its child is removed.
    for prefix in [2, 1, 0] {
        let sibling = (1..40_000)
            .map(project_at)
            .find(|project| {
                let id = project.entity().to_string();
                id[..prefix] == path[3][..prefix]
                    && id.as_bytes()[prefix] != path[3].as_bytes()[prefix]
            })
            .unwrap();
        append_records(|| repo.open(), &[sibling]);
    }
    let before = store.head().unwrap().tree();
    let backend = repo.open();
    let guard = backend.lock(|_| {}).unwrap();
    let mut candidates: Vec<_> = ["type", "first shard", "second shard", "entity"]
        .into_iter()
        .enumerate()
        .map(|(depth, part)| {
            (
                part,
                without_entry(&backend, &guard, before, &path[..=depth]),
            )
        })
        .collect();
    let config = backend
        .write_blob(
            &guard,
            b"{\"format\":1,\"store\":\"10000000000000000000000000\"}\n",
        )
        .unwrap();
    let mut root = backend.tree(before).unwrap();
    root.iter_mut()
        .find(|entry| entry.name == b"config.json")
        .unwrap()
        .id = config;
    candidates.push(("config", backend.write_tree(&guard, root).unwrap()));
    let mut root = backend.tree(before).unwrap();
    root.iter_mut()
        .find(|entry| entry.name == b"project")
        .unwrap()
        .mode = BLOB_MODE;
    candidates.push(("mode", backend.write_tree(&guard, root).unwrap()));

    for (case, tree) in candidates {
        let old = store.tip().unwrap();
        let new = backend
            .write_commit(
                &guard,
                Commit {
                    tree,
                    parents: vec![old],
                },
                &META,
            )
            .unwrap();
        assert_eq!(
            backend.compare_and_swap(&guard, Some(old), new).unwrap(),
            Swap::Moved
        );
        if case == "mode" {
            assert!(matches!(store.head(), Err(Error::TreeMode { .. })));
        } else {
            let head = store.head().unwrap();
            assert!(
                head.changed_since(before).is_none(),
                "accepted delta for changed {case}: {tree}"
            );
            if case == "entity" {
                let Diff::Changes(changes) = head.diff_since(Some(before)).unwrap() else {
                    panic!("the base tree is present");
                };
                assert!(
                    matches!(changes.as_slice(), [LogDelta::Remove(EntityType::Project, id)] if id.to_string() == path[3])
                );
            } else if case == "config" {
                assert!(
                    matches!(head.diff_since(Some(before)), Ok(Diff::Changes(changes)) if changes.is_empty())
                );
            }
        }
    }
}

#[test]
fn a_diff_reports_removals_even_when_the_whole_type_left_the_tree() {
    let repo = GixFixture::new();
    let store = Store::init(repo.open(), &META, |_| {}).unwrap();
    let original = project();
    let entity = original.entity();
    append_records(|| repo.open(), &[original]);
    let before = store.head().unwrap().tree();
    let backend = repo.open();
    let guard = backend.lock(|_| {}).unwrap();
    let tree = without_entry(&backend, &guard, before, &["project"]);
    let old = store.tip().unwrap();
    let new = backend
        .write_commit(
            &guard,
            Commit {
                tree,
                parents: vec![],
            },
            &META,
        )
        .unwrap();
    assert_eq!(
        backend.compare_and_swap(&guard, Some(old), new).unwrap(),
        Swap::Moved
    );

    let head = store.head().unwrap();
    let Diff::Changes(changes) = head.diff_since(Some(before)).unwrap() else {
        panic!("the base tree is present");
    };

    assert!(
        matches!(changes.as_slice(), [LogDelta::Remove(EntityType::Project, id)] if *id == entity)
    );
}

#[test]
fn a_diff_without_a_base_lists_every_log() {
    let repo = GixFixture::new();
    let store = Store::init(repo.open(), &META, |_| {}).unwrap();
    let records = [project(), project_at(1)];
    for record in &records {
        append_records(|| repo.open(), std::slice::from_ref(record));
    }

    let Diff::Changes(changes) = store.head().unwrap().diff_since(None).unwrap() else {
        panic!("an empty base needs no tree read");
    };

    let mut ids: Vec<_> = changes
        .into_iter()
        .map(|change| match change {
            LogDelta::Upsert(log) => log.entity(),
            LogDelta::Remove(..) => panic!("an empty base has no removals"),
        })
        .collect();
    ids.sort_unstable();
    let mut expected = records.map(|record| record.entity());
    expected.sort_unstable();
    assert_eq!(ids, expected);
}

#[test]
fn a_missing_base_root_is_unavailable() {
    let repo = GixFixture::new();
    let store = Store::init(repo.open(), &META, |_| {}).unwrap();

    assert!(matches!(
        store.head().unwrap().diff_since(Some([9; 20].into())),
        Ok(Diff::UnavailableBase)
    ));
}

#[test]
fn an_unreadable_subtree_errors_at_the_target_but_only_invalidates_a_base() {
    let repo = GixFixture::new();
    let backend = repo.open();
    let store = Store::init(repo.open(), &META, |_| {}).unwrap();
    let good = store.head().unwrap();
    let guard = backend.lock(|_| {}).unwrap();
    let missing: ObjectId = [9; 20].into();
    let mut entries = backend.tree(good.tree()).unwrap();
    entries.push(Entry {
        name: b"task".to_vec(),
        id: missing,
        mode: TREE_MODE,
    });
    let bad_root = backend.write_tree(&guard, entries).unwrap();
    let bad_commit = backend
        .write_commit(
            &guard,
            Commit {
                tree: bad_root,
                parents: vec![],
            },
            &META,
        )
        .unwrap();
    assert_eq!(
        backend
            .compare_and_swap(&guard, Some(good.tip()), bad_commit)
            .unwrap(),
        Swap::Moved
    );

    let bad = store.head().unwrap();
    assert!(matches!(
        bad.diff_since(Some(good.tree())),
        Err(Error::Backend(_))
    ));
    assert!(matches!(
        good.diff_since(Some(bad.tree())),
        Ok(Diff::UnavailableBase)
    ));
}

fn without_entry(backend: &Git, guard: &Guard, tree: ObjectId, path: &[&str]) -> ObjectId {
    let mut entries = backend.tree(tree).unwrap();
    let (name, rest) = path.split_first().unwrap();
    let index = entries
        .iter()
        .position(|entry| entry.name == name.as_bytes())
        .unwrap();
    if rest.is_empty() {
        entries.remove(index);
    } else {
        entries[index].id = without_entry(backend, guard, entries[index].id, rest);
    }
    assert!(!entries.is_empty());
    backend.write_tree(guard, entries).unwrap()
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
