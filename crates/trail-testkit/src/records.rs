use std::collections::BTreeMap;

use trail_backend::{BLOB_MODE, Commit, CommitMeta, Entry, Swap, TREE_MODE};
use trail_backend_gix::{Git, Guard};
use trail_id::EntityId;
use trail_layout::{StoreRef, entity_path};
use trail_name_grammar::TypeName;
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
    append_records_on(open, entity_type(&records[0]), records);
}

/// Uses a specified ref, so tests can put records of an unknown type on it.
pub fn append_records_on(open: impl Fn() -> Git, ty: EntityType, records: &[Record]) {
    let store = Store::open(open()).unwrap();
    let backend = open();
    let guard = backend.lock(|_| {}).unwrap();
    let snapshot = store.snapshot(ty).unwrap();
    let mut logs = Logs::new();
    extend(&mut logs, &snapshot, records.to_vec());
    let parents = snapshot.tip().into_iter().collect();
    move_to_commit(&backend, &guard, ty, snapshot.tip(), &logs, parents);
}

/// Merges the commit `other` into the entity ref of `ty` as a merge does: a
/// commit with the parents tip and `other`, whose logs are the union of both
/// and of `appended` (storage spec 11.1, 12.6). Returns it.
pub fn merge_commit(
    open: impl Fn() -> Git,
    ty: EntityType,
    other: ObjectId,
    appended: &[Record],
) -> ObjectId {
    let store = Store::open(open()).unwrap();
    let backend = open();
    let guard = backend.lock(|_| {}).unwrap();
    let ours = store.snapshot(ty).unwrap();
    let tip = ours.tip().expect("a merge has a local tip");
    let mut logs = Logs::new();
    let theirs = store.snapshot_at(ty, Some(other)).unwrap();
    for log in theirs.logs().unwrap() {
        extend(&mut logs, &ours, log.records);
    }
    extend(&mut logs, &ours, appended.to_vec());
    move_to_commit(&backend, &guard, ty, Some(tip), &logs, vec![tip, other])
}

/// The new records of each log that a commit changes.
type Logs = BTreeMap<(TypeName, EntityId), Vec<Record>>;

fn entity_type(record: &Record) -> EntityType {
    EntityType::from_name(record.entity_type()).expect("the entity has a store ref")
}

/// Adds `records` to the logs that `logs` holds, each starting from what `ours`
/// holds of it.
fn extend(logs: &mut Logs, ours: &Snapshot<'_>, records: Vec<Record>) {
    for record in records {
        let ty: TypeName = record.entity_type().parse().unwrap();
        let entity = record.entity();
        logs.entry((ty.clone(), entity))
            .or_insert_with(|| {
                ours.log(&ty, entity)
                    .unwrap()
                    .map_or_else(Vec::new, |stored| stored.records)
            })
            .push(record);
    }
}

/// Commits `logs` over the tree of `old` and moves the entity ref there.
fn move_to_commit(
    backend: &Git,
    guard: &Guard,
    ty: EntityType,
    old: Option<ObjectId>,
    logs: &Logs,
    parents: Vec<ObjectId>,
) -> ObjectId {
    let mut root = old.map(|tip| backend.commit(tip).unwrap().tree);
    for ((type_name, entity), records) in logs {
        let log = trail_prolly::Log::build(records.clone()).unwrap();
        let log_tree = write_log(backend, guard, log.entries());
        let path = entity_path(type_name, *entity);
        let path = path.each_ref().map(String::as_bytes);
        root = Some(graft(backend, guard, root, &path, log_tree));
    }
    let commit = Commit {
        tree: root.expect("a commit changes at least one log"),
        parents,
    };
    let new = backend.write_commit(guard, commit, &META).unwrap();
    let swap = backend
        .compare_and_swap(guard, StoreRef::Entity(ty), old, new)
        .unwrap();
    assert_eq!(swap, Swap::Moved);
    new
}

fn write_log(backend: &Git, guard: &Guard, entries: &[trail_prolly::Entry]) -> ObjectId {
    let entries = entries
        .iter()
        .map(|entry| {
            let (mode, id) = match entry {
                trail_prolly::Entry::Chunk { bytes, .. } => {
                    (BLOB_MODE, backend.write_blob(guard, bytes).unwrap())
                }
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
