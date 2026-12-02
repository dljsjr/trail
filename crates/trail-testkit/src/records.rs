use trail_backend::{BLOB_MODE, Backend, Commit, CommitMeta, Entry, Swap, TREE_MODE};
use trail_layout::{StoreRef, entity_path};
use trail_op::{EntityType, Record};
use trail_store::Store;

const META: CommitMeta<'static> = CommitMeta {
    name: "Test User",
    email: "test@example.com",
    seconds: 0,
    message: "Append test records",
};

/// Adds `records`, which all belong to one entity, to its log with none of the
/// checks that a writer makes, as a merge or a newer version of Trail would.
/// `open` gives a backend of the repository that holds the store.
pub fn append_records<B: Backend>(open: impl Fn() -> B, records: &[Record]) {
    let entity = records[0].entity();
    let entity_type =
        EntityType::from_name(records[0].entity_type()).expect("the entity has a store ref");
    let type_name = records[0].entity_type().parse().unwrap();
    let store = Store::open(open()).unwrap();
    let backend = open();
    let guard = backend.lock(|_| {}).unwrap();
    let snapshot = store.snapshot(entity_type).unwrap();
    let mut log = snapshot
        .log(&type_name, entity)
        .unwrap()
        .map_or_else(Vec::new, |stored| stored.records);
    log.extend_from_slice(records);
    let log = trail_prolly::Log::build(log).unwrap();
    let log_tree = write_log(&backend, &guard, log.entries());
    let old = snapshot.tip();
    let root = old.map(|tip| backend.commit(tip).unwrap().tree);
    let path = entity_path(&type_name, entity);
    let path = path.each_ref().map(String::as_bytes);
    let tree = graft(&backend, &guard, root, &path, log_tree);
    let commit = Commit {
        tree,
        parents: old.into_iter().collect(),
    };
    let new = backend.write_commit(&guard, commit, &META).unwrap();
    let swap = backend
        .compare_and_swap(&guard, StoreRef::Entity(entity_type), old, new)
        .unwrap();
    assert_eq!(swap, Swap::Moved);
}

fn write_log<B: Backend>(
    backend: &B,
    guard: &B::Guard<'_>,
    entries: &[trail_prolly::Entry],
) -> B::Id {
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
fn graft<B: Backend>(
    backend: &B,
    guard: &B::Guard<'_>,
    root: Option<B::Id>,
    path: &[&[u8]],
    leaf: B::Id,
) -> B::Id {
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
