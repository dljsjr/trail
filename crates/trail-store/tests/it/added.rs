use trail_backend_gix::{BLOB_MODE, Git, Swap, TREE_MODE};
use trail_id::EntityId;
use trail_layout::entity_path;
use trail_object_id::ObjectId;
use trail_op::{CanonicalObject, EntityType, OpKind, Record};
use trail_store::{NewOperation, NewOrigin, Store};
use trail_testkit::{GixFixture, merge_commit};

use crate::META;

type GitId = ObjectId;

const TASKS: EntityType = EntityType::Task;
const ZERO: &str = "0000000000000000000000000000000000000000000000000000";

fn store(repo: &GixFixture) -> Store {
    Store::init(repo.open(), &META, |_| {}).unwrap()
}

fn operation(kind: OpKind, payload: &str) -> NewOperation {
    NewOperation {
        kind,
        payload: CanonicalObject::from_bytes(payload.as_bytes()).unwrap(),
        origin: NewOrigin::Command(ZERO.parse().unwrap()),
        ts: 100_u64.try_into().unwrap(),
        resolves: Default::default(),
    }
}

fn create() -> NewOperation {
    operation(
        OpKind::Create,
        &format!(
            r#"{{"fields":{{"title":"New task"}},"placement":{{"kind":"task","project":"{ZERO}"}}}}"#
        ),
    )
}

fn body(text: &str) -> NewOperation {
    operation(OpKind::SetBody, &format!(r#"{{"body":"{text}"}}"#))
}

/// Commits one command on the data ref and returns the new tip and what it
/// appended.
fn commit(
    store: &Store,
    commands: Vec<(Option<EntityId>, Vec<NewOperation>)>,
) -> (ObjectId, Vec<Record>) {
    let mut lock = store.lock(|_| {}).unwrap();
    let mut txn = lock.txn().unwrap();
    let mut appended = Vec::new();
    for (entity, operations) in commands {
        appended.extend(
            txn.append(TASKS, entity, operations)
                .unwrap()
                .records()
                .cloned(),
        );
    }
    (txn.commit(&META).unwrap().confirm().unwrap().new, appended)
}

#[test]
fn entity_history_does_not_read_an_unrelated_log() {
    let repo = GixFixture::new();
    let store = store(&repo);
    let (before, created) = commit(&store, vec![(None, vec![create()]), (None, vec![create()])]);
    let target = created[0].entity();
    let unrelated = created[1].entity();
    let (after, appended) = commit(
        &store,
        vec![
            (Some(target), vec![body("a")]),
            (Some(unrelated), vec![body("b")]),
        ],
    );
    let tree = store.snapshot().unwrap().log_id(TASKS, unrelated).unwrap();
    let chunks = repo.open().tree(tree).unwrap();
    let [chunk] = chunks.as_slice() else {
        panic!("expected one history part");
    };
    remove_object(&repo, chunk.id);

    let added = store.with_entity_history(TASKS, target, |mut history| {
        let before = history.commit(before).unwrap().log.unwrap();
        let after = history.commit(after).unwrap().log.unwrap();
        history.additions(before, after).unwrap()
    });

    assert_eq!(added, [appended[0].id()].into());
}

#[test]
fn membership_reads_the_middle_history_part_even_at_its_first_record() {
    let repo = GixFixture::new();
    let store = store(&repo);
    let (_, created) = commit(&store, vec![(None, vec![create()])]);
    let task = created[0].entity();
    let large = "x".repeat(65_536);
    let (tip, later) = commit(
        &store,
        vec![(
            Some(task),
            vec![body(&large), body("short"), body(&large), body(&large)],
        )],
    );
    let tree = store.snapshot().unwrap().log_id(TASKS, task).unwrap();
    let chunks = repo.open().tree(tree).unwrap();
    let [earlier, _, after] = chunks.as_slice() else {
        panic!("expected three history parts");
    };
    remove_object(&repo, earlier.id);
    remove_object(&repo, after.id);

    store.with_entity_history(TASKS, task, |mut history| {
        let log = history.commit(tip).unwrap().log.unwrap();
        for record in &later[1..=2] {
            assert!(history.contains(log, record).unwrap());
        }
    });
}

#[test]
fn a_checked_tip_can_answer_membership_without_reopening_its_blob() {
    let repo = GixFixture::new();
    let store = store(&repo);
    let (tip, created) = commit(&store, vec![(None, vec![create(), body("checked")])]);
    let task = created[0].entity();
    let log = store.snapshot().unwrap().log(TASKS, task).unwrap().unwrap();
    let chunks = repo.open().tree(log.object_id()).unwrap();
    let [chunk] = chunks.as_slice() else {
        panic!("expected one history part");
    };
    remove_object(&repo, chunk.id);

    store.with_entity_history(TASKS, task, |mut history| {
        history.seed(&log).unwrap();
        let tree = history.commit(tip).unwrap().log.unwrap();
        assert!(history.contains(tree, log.records().last()).unwrap());
    });
}

#[test]
fn a_diff_of_loaded_trees_does_not_read_their_commits_again() {
    let repo = GixFixture::new();
    let store = store(&repo);
    let (before, created) = commit(&store, vec![(None, vec![create()])]);
    let entity = created[0].entity();
    let (after, appended) = commit(&store, vec![(Some(entity), vec![body("New body")])]);
    store.with_entity_history(TASKS, entity, |mut history| {
        let old = history.commit(before).unwrap().log.unwrap();
        let new = history.commit(after).unwrap().log.unwrap();
        remove_object(&repo, before);
        assert_eq!(
            history.additions(old, new).unwrap(),
            [appended[0].id()].into()
        );
    });
}

#[test]
fn a_newer_record_stops_store_reads_and_appends_without_reporting_damage() {
    let repo = GixFixture::new();
    let store = store(&repo);
    let (before, created) = commit(&store, vec![(None, vec![create()])]);
    let entity = created[0].entity();
    let record =
        format!(r#"{{"entity":"{entity}","lamport":2,"op":"teleport","type":"task","v":2}}"#);
    trail_testkit::append_unchecked_record(|| repo.open(), TASKS, entity, record.as_bytes());
    let snapshot = store.snapshot().unwrap();
    let tip = snapshot.tip();
    let mut lock = store.lock(|_| {}).unwrap();
    let mut txn = lock.txn().unwrap();

    for error in [
        snapshot.log(TASKS, entity).unwrap_err(),
        store
            .with_entity_history(TASKS, entity, |mut history| {
                let old = history.commit(before).unwrap().log.unwrap();
                let new = history.commit(tip).unwrap().log.unwrap();
                history.additions(old, new)
            })
            .unwrap_err(),
        txn.append(TASKS, Some(entity), vec![body("new body")])
            .unwrap_err(),
    ] {
        assert_eq!(
            error.to_string(),
            "Trail data was written by a newer version of Trail"
        );
    }
}

#[test]
fn a_merge_adds_to_each_parent_what_the_other_one_brought() {
    let repo = GixFixture::new();
    let store = store(&repo);
    let backend = repo.open();
    let (base, created) = commit(&store, vec![(None, vec![create()])]);
    let task = created[0].entity();
    let (left, left_appended) = commit(&store, vec![(Some(task), vec![body("left")])]);
    reset(&backend, base);
    let (right, right_appended) = commit(&store, vec![(Some(task), vec![body("right")])]);

    let merge = merge_commit(|| repo.open(), left, &[]);

    store.with_entity_history(TASKS, task, |mut history| {
        let tip = history.commit(merge).unwrap();
        assert_eq!(tip.parents, [right, left]);
        let log = tip.log.unwrap();
        for (parent, added) in [(right, left_appended), (left, right_appended)] {
            let parent = history.commit(parent).unwrap().log.unwrap();
            assert_eq!(
                history.additions(parent, log).unwrap(),
                [added[0].id()].into()
            );
        }
    });
}

fn reset(repository: &Git, commit: GitId) {
    let guard = repository.lock(|_| {}).unwrap();

    let old = repository.tip().unwrap();
    let swap = repository.compare_and_swap(&guard, old, commit).unwrap();
    assert_eq!(swap, Swap::Moved);
}

#[test]
fn a_commit_to_a_long_log_reads_only_the_history_parts_that_changed() {
    let repo = GixFixture::new();
    let store = store(&repo);
    let (_, created) = commit(&store, vec![(None, vec![create()])]);
    let entity = created[0].entity();
    // A record this large ends a chunk. More than 128 chunks forces an index.
    let text = "x".repeat(65_536);
    let changes = (0..129)
        .map(|number| body(&format!("{text}{number}")))
        .collect();
    let (old, _) = commit(&store, vec![(Some(entity), changes)]);
    let (new, appended) = commit(&store, vec![(Some(entity), vec![body("Last write")])]);
    drop(store);

    let backend = repo.open();
    let unchanged = first_chunk(&backend, old, entity);
    assert_eq!(first_chunk(&backend, new, entity), unchanged);
    assert!(!backend.blob(unchanged).unwrap().is_empty());
    remove_object(&repo, unchanged);
    let reopened = repo.open();
    assert!(reopened.blob(unchanged).is_err());
    let store = Store::open(reopened).unwrap();

    store.with_entity_history(TASKS, entity, |mut history| {
        let old = history.commit(old).unwrap().log.unwrap();
        let new = history.commit(new).unwrap().log.unwrap();
        assert!(history.additions(old, old).unwrap().is_empty());
        assert_eq!(
            history.additions(old, new).unwrap(),
            [appended[0].id()].into()
        );
    });
}

fn remove_object(repo: &GixFixture, id: GitId) {
    let hex = id.to_string();
    std::fs::remove_file(repo.path().join("objects").join(&hex[..2]).join(&hex[2..])).unwrap();
}

fn first_chunk(backend: &Git, commit: GitId, entity: EntityId) -> GitId {
    let mut tree = backend.commit(commit).unwrap().tree;
    for name in entity_path(EntityType::Task, entity).components() {
        tree = backend
            .tree(tree)
            .unwrap()
            .into_iter()
            .find(|entry| entry.name == name.as_bytes())
            .unwrap()
            .id;
    }
    let first = |tree| backend.tree(tree).unwrap().into_iter().next().unwrap();
    let mut entry = first(tree);
    assert_eq!(entry.mode, TREE_MODE);
    while entry.mode == TREE_MODE {
        entry = first(entry.id);
    }
    assert_eq!(entry.mode, BLOB_MODE);
    entry.id
}
