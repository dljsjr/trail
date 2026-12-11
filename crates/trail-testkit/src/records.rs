use std::collections::BTreeMap;

use trail_backend_gix::{BLOB_MODE, Commit, CommitMeta, Entry, Git, Guard, Swap, TREE_MODE};
use trail_id::EntityId;
use trail_layout::entity_path;
use trail_object_id::ObjectId;
use trail_op::{EntityType, Record};
use trail_store::{Snapshot, Store};

const META: CommitMeta<'static> = CommitMeta {
    name: "Test User",
    email: "test@example.com",
    seconds: 0,
    message: "Append test records",
};

/// Adds `records`, which all belong to one entity, to its log with none of the
/// checks that a writer makes, as a merge or a newer version of Trail would.
/// `open` gives a backend of the repository that holds the store.
pub fn append_records(open: impl Fn() -> Git, records: &[Record]) {
    let store = Store::open(open()).unwrap();
    let backend = open();
    let guard = backend.lock(|_| {}).unwrap();
    let snapshot = store.snapshot().unwrap();
    let mut logs = Logs::new();
    extend(&mut logs, &snapshot, records.to_vec());
    let tip = snapshot.tip();
    move_to_commit(&backend, &guard, tip, &logs, vec![tip]);
}

/// Appends a record that this Trail may not be able to parse. The fixture's
/// existing log and the appended record must fit into one history part.
pub fn append_unchecked_record(
    open: impl Fn() -> Git,
    ty: EntityType,
    entity: EntityId,
    line: &[u8],
) {
    let store = Store::open(open()).unwrap();
    let backend = open();
    let guard = backend.lock(|_| {}).unwrap();
    let snapshot = store.snapshot().unwrap();
    let stored = snapshot.log(ty, entity).unwrap().unwrap();
    let log = trail_prolly::Log::build(stored.into_parts().1.into_vec()).unwrap();
    let [trail_prolly::Entry::Chunk { name, bytes }] = log.entries() else {
        panic!("the fixture must hold a single history part");
    };
    let mut bytes = bytes.clone();
    bytes.extend_from_slice(line);
    bytes.push(b'\n');
    let entries = [trail_prolly::Entry::Chunk {
        name: name.clone(),
        bytes,
    }];
    let leaf = write_log(&backend, &guard, &entries);
    let path = entity_path(ty, entity);
    let path = path.components().map(str::as_bytes);
    let tip = snapshot.tip();
    let root = backend.commit(tip).unwrap().tree;
    let tree = graft(&backend, &guard, Some(root), &path, leaf);
    commit_tree(&backend, &guard, tip, tree, vec![tip]);
}

/// Writes `records` at a chosen location, even if they belong elsewhere.
pub fn replace_log(backend: &Git, ty: EntityType, entity: EntityId, records: Vec<Record>) {
    let guard = backend.lock(|_| {}).unwrap();
    let tip = backend.tip().unwrap().unwrap();
    move_to_commit(
        backend,
        &guard,
        tip,
        &Logs::from([((ty, entity), records)]),
        vec![tip],
    );
}

/// Merges the commit `other` into the data ref: a
/// commit with the parents tip and `other`, whose logs are the union of both
/// and of `appended`. Returns it.
pub fn merge_commit(open: impl Fn() -> Git, other: ObjectId, appended: &[Record]) -> ObjectId {
    let store = Store::open(open()).unwrap();
    let backend = open();
    let guard = backend.lock(|_| {}).unwrap();
    let ours = store.snapshot().unwrap();
    let tip = ours.tip();
    let mut logs = Logs::new();
    let theirs = store.snapshot_at(other).unwrap();
    for ty in EntityType::ALL {
        for log in theirs.logs(ty).unwrap() {
            extend(&mut logs, &ours, log.into_parts().1.into_vec());
        }
    }
    extend(&mut logs, &ours, appended.to_vec());
    move_to_commit(&backend, &guard, tip, &logs, vec![tip, other])
}

/// The new records of each log that a commit changes.
type Logs = BTreeMap<(EntityType, EntityId), Vec<Record>>;

/// Adds `records` to the logs that `logs` holds, each starting from what `ours`
/// holds of it.
fn extend(logs: &mut Logs, ours: &Snapshot<'_>, records: Vec<Record>) {
    for record in records {
        let entity = record.entity();
        let ty = record.entity_type();
        logs.entry((ty, entity))
            .or_insert_with(|| {
                ours.log(ty, entity)
                    .unwrap()
                    .map_or_else(Vec::new, |stored| stored.into_parts().1.into_vec())
            })
            .push(record);
    }
}

/// Commits `logs` over the tree of `old` and moves the data ref there.
fn move_to_commit(
    backend: &Git,
    guard: &Guard,
    old: ObjectId,
    logs: &Logs,
    parents: Vec<ObjectId>,
) -> ObjectId {
    let mut root = backend.commit(old).unwrap().tree;
    for (&(ty, entity), records) in logs {
        let log = trail_prolly::Log::build(records.clone()).unwrap();
        let log_tree = write_log(backend, guard, log.entries());
        let path = entity_path(ty, entity);
        let path = path.components().map(str::as_bytes);
        root = graft(backend, guard, Some(root), &path, log_tree);
    }
    commit_tree(backend, guard, old, root, parents)
}

fn commit_tree(
    backend: &Git,
    guard: &Guard,
    old: ObjectId,
    tree: ObjectId,
    parents: Vec<ObjectId>,
) -> ObjectId {
    let new = backend
        .write_commit(guard, Commit { tree, parents }, &META)
        .unwrap();
    let swap = backend.compare_and_swap(guard, Some(old), new).unwrap();
    assert_eq!(swap, Swap::Moved);
    new
}

fn write_log(backend: &Git, guard: &Guard, entries: &[trail_prolly::Entry]) -> ObjectId {
    let entries = entries
        .iter()
        .map(|entry| {
            let (mode, id) = match entry {
                trail_prolly::Entry::Chunk { bytes, .. } => (
                    BLOB_MODE,
                    backend.write_blob(guard, bytes.as_slice()).unwrap(),
                ),
                trail_prolly::Entry::Index { entries, .. } => {
                    (TREE_MODE, write_log(backend, guard, entries))
                }
            };
            Entry {
                name: entry.name().as_str().as_bytes().to_vec(),
                mode,
                id,
            }
        })
        .collect();
    backend.write_tree(guard, entries).unwrap()
}

/// The tree `root` with the tree `leaf` at `path`.
fn graft(
    backend: &Git,
    guard: &Guard,
    root: Option<ObjectId>,
    path: &[&[u8]],
    leaf: ObjectId,
) -> ObjectId {
    let Some((name, rest)) = path.split_first() else {
        return leaf;
    };
    let mut entries = root.map_or_else(Vec::new, |tree| backend.tree(tree).unwrap());
    let child = entries
        .iter()
        .position(|entry| entry.name == *name)
        .map(|position| entries.remove(position).id);
    entries.push(Entry {
        name: name.to_vec(),
        mode: TREE_MODE,
        id: graft(backend, guard, child, rest, leaf),
    });
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    backend.write_tree(guard, entries).unwrap()
}
