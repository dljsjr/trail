use std::{cell::Cell, fmt::Display, path::PathBuf, rc::Rc};

use trail_backend::{Backend, Commit, CommitMeta, Entry, Swap, TREE_MODE, TrackingTips};
use trail_backend_mem::Mem;
use trail_config::MinKeyLength;
use trail_id::EntityId;
use trail_layout::{RemoteName, StoreRef, entity_path};
use trail_op::{CanonicalObject, EntityType, OpKind, Record, Source};
use trail_store::{NewOperation, Store};
use trail_testkit::merge_commit;

use crate::META;

const TASKS: EntityType = EntityType::Task;
const ZERO: &str = "0000000000000000000000000000000000000000000000000000";

fn store() -> Store<Mem> {
    Store::init(
        Mem::default(),
        MinKeyLength::default(),
        &META,
        |_| {},
        &mut (),
    )
    .unwrap()
}

fn operation(kind: OpKind, payload: &str) -> NewOperation {
    NewOperation {
        entity_type: TASKS,
        kind,
        payload: CanonicalObject::from_bytes(payload.as_bytes()).unwrap(),
        author: Some(ZERO.parse().unwrap()),
        source: Source::Command,
        ts: 100,
        resolves: vec![],
        meta: None,
    }
}

fn create() -> NewOperation {
    operation(
        OpKind::Create,
        &format!(
            r#"{{"fields":{{"title":"New task"}},"placement":{{"kind":"task","parent":null,"project":"{ZERO}"}}}}"#
        ),
    )
}

fn body(text: &str) -> NewOperation {
    operation(OpKind::SetBody, &format!(r#"{{"body":"{text}"}}"#))
}

/// Commits one command on the tasks ref and returns the new tip and what it
/// appended.
fn commit<B: Backend>(
    store: &Store<B>,
    commands: Vec<(Option<EntityId>, Vec<NewOperation>)>,
) -> (B::Id, Vec<Record>) {
    let lock = store.lock(|_| {}).unwrap();
    let mut txn = lock.txn(TASKS).unwrap();
    let mut appended = Vec::new();
    for (entity, operations) in commands {
        appended.extend_from_slice(txn.append(entity, operations).unwrap());
    }
    (txn.commit(&META, &mut ()).unwrap().new, appended)
}

fn sorted(mut records: Vec<Record>) -> Vec<Record> {
    records.sort_by_key(Record::id);
    records
}

#[test]
fn a_commit_adds_to_its_parent_exactly_what_it_appended() {
    let store = store();
    let (first, created) = commit(&store, vec![(None, vec![create()]), (None, vec![create()])]);
    let entity = created[0].entity();
    let (second, appended) = commit(&store, vec![(Some(entity), vec![body("a"), body("b")])]);

    assert_eq!(store.parents(first).unwrap(), []);
    assert_eq!(store.parents(second).unwrap(), [first]);
    assert_eq!(
        sorted(store.added(TASKS, None, first).unwrap()),
        sorted(created)
    );
    assert_eq!(
        sorted(store.added(TASKS, Some(first), second).unwrap()),
        sorted(appended)
    );
    assert_eq!(store.added(TASKS, Some(second), second).unwrap(), []);
}

#[test]
fn a_merge_adds_to_each_parent_what_the_other_one_brought() {
    let repository = Mem::default();
    let store = Store::init(
        repository.clone(),
        MinKeyLength::default(),
        &META,
        |_| {},
        &mut (),
    )
    .unwrap();
    let (base, created) = commit(&store, vec![(None, vec![create()])]);
    let task = created[0].entity();
    let (left, left_appended) = commit(&store, vec![(Some(task), vec![body("left")])]);
    reset(&repository, base);
    let (right, right_appended) = commit(&store, vec![(Some(task), vec![body("right")])]);

    let merge = merge_commit(|| repository.clone(), TASKS, left, &[]);

    assert_eq!(store.parents(merge).unwrap(), [right, left]);
    assert_eq!(
        store.added(TASKS, Some(right), merge).unwrap(),
        left_appended
    );
    assert_eq!(
        store.added(TASKS, Some(left), merge).unwrap(),
        right_appended
    );
}

fn reset(repository: &Mem, commit: u64) {
    let guard = repository.lock(|_| {}).unwrap();
    let name = StoreRef::Entity(TASKS);
    let old = repository.tip(name).unwrap();
    let swap = repository
        .compare_and_swap(&guard, name, old, commit)
        .unwrap();
    assert_eq!(swap, Swap::Moved);
}

/// Delegates to the in-memory backend and counts the blobs read.
struct CountingBlobs {
    inner: Mem,
    reads: Rc<Cell<usize>>,
}

impl Backend for CountingBlobs {
    type Id = <Mem as Backend>::Id;
    type Error = <Mem as Backend>::Error;
    type Guard<'a> = <Mem as Backend>::Guard<'a>;

    fn lock(&self, waiting: impl FnOnce(&dyn Display)) -> Result<Self::Guard<'_>, Self::Error> {
        self.inner.lock(waiting)
    }
    fn tracking_ref(&self) -> Result<Option<String>, Self::Error> {
        self.inner.tracking_ref()
    }
    fn tracking_tips(&self, remote: &RemoteName) -> Result<TrackingTips<Self::Id>, Self::Error> {
        self.inner.tracking_tips(remote)
    }
    fn tip(&self, name: StoreRef) -> Result<Option<Self::Id>, Self::Error> {
        self.inner.tip(name)
    }
    fn commit(&self, id: Self::Id) -> Result<Commit<Self::Id>, Self::Error> {
        self.inner.commit(id)
    }
    fn tree(&self, id: Self::Id) -> Result<Vec<Entry<Self::Id>>, Self::Error> {
        self.inner.tree(id)
    }
    fn blob(&self, id: Self::Id) -> Result<Vec<u8>, Self::Error> {
        self.reads.set(self.reads.get() + 1);
        self.inner.blob(id)
    }
    fn write_blob(&self, guard: &Self::Guard<'_>, bytes: &[u8]) -> Result<Self::Id, Self::Error> {
        self.inner.write_blob(guard, bytes)
    }
    fn write_tree(
        &self,
        guard: &Self::Guard<'_>,
        entries: Vec<Entry<Self::Id>>,
    ) -> Result<Self::Id, Self::Error> {
        self.inner.write_tree(guard, entries)
    }
    fn write_commit(
        &self,
        guard: &Self::Guard<'_>,
        value: Commit<Self::Id>,
        meta: &CommitMeta<'_>,
    ) -> Result<Self::Id, Self::Error> {
        self.inner.write_commit(guard, value, meta)
    }
    fn compare_and_swap(
        &self,
        guard: &Self::Guard<'_>,
        name: StoreRef,
        expected: Option<Self::Id>,
        new: Self::Id,
    ) -> Result<Swap<Self::Id>, Self::Error> {
        self.inner.compare_and_swap(guard, name, expected, new)
    }
    fn gc_pid(&self) -> Option<PathBuf> {
        self.inner.gc_pid()
    }
    fn read_back(&self, guard: &Self::Guard<'_>, commit: Self::Id) -> Result<(), Self::Error> {
        self.inner.read_back(guard, commit)
    }
}

/// A long task's log has many history parts under index levels (storage
/// spec 8.4); a commit that appends to it adds only what it appended, and
/// reading that reads only the parts that changed.
#[test]
fn a_commit_to_a_long_log_adds_its_changes_and_reads_only_the_parts_that_changed() {
    let reads = Rc::new(Cell::new(0));
    let repository = Mem::default();
    let store = Store::init(
        CountingBlobs {
            inner: repository.clone(),
            reads: reads.clone(),
        },
        MinKeyLength::default(),
        &META,
        |_| {},
        &mut (),
    )
    .unwrap();
    let (_, created) = commit(&store, vec![(None, vec![create()]), (None, vec![create()])]);
    let entity = created[0].entity();
    // Longer than the smallest history part, so a log soon has more parts
    // than one node holds. Where the parts end depends on random ids.
    let long = "x".repeat(9_000);
    let mut tip = commit(&store, vec![(Some(entity), vec![body("short")])]).0;
    let mut writes_under_an_index = 0;

    for number in 0.. {
        let change = body(&format!("{long}{number}"));
        let (next, appended) = commit(&store, vec![(Some(entity), vec![change])]);
        reads.set(0);

        let added = store.added(TASKS, Some(tip), next).unwrap();

        assert_eq!(added, appended, "write {number}");
        // The last part before the write, and the one or two that replace it.
        assert!(
            reads.get() <= 3,
            "write {number} read {} blobs",
            reads.get()
        );
        tip = next;
        if levels(&repository, tip, entity) > 1 {
            writes_under_an_index += 1;
        }
        if writes_under_an_index == 10 {
            break;
        }
    }
}

/// The tree levels of a log, from its directory down to its history parts.
fn levels(repository: &Mem, commit: u64, entity: EntityId) -> usize {
    let mut tree = repository.commit(commit).unwrap().tree;
    for name in entity_path(&"task".parse().unwrap(), entity) {
        tree = repository
            .tree(tree)
            .unwrap()
            .into_iter()
            .find(|entry| entry.name == name.as_bytes())
            .unwrap()
            .id;
    }
    let mut levels = 1;
    loop {
        let first = repository.tree(tree).unwrap().swap_remove(0);
        if first.mode != TREE_MODE {
            return levels;
        }
        tree = first.id;
        levels += 1;
    }
}
