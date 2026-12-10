use trail_backend_gix::{Git, Swap};
use trail_id::EntityId;
use trail_layout::{DATA_REF, entity_path};
use trail_object_id::ObjectId;
use trail_op::{
    CanonicalObject, EntityType, OpKind, Operation, OperationData, Origin, Record, Subject,
};
use trail_recovery::{Recover, Recovery};
use trail_store::{
    Integration, MergeAuthor, MergeLog, MergeObserver, NewOperation, Receipt, RefObserver, Store,
    StoredLog,
};
use trail_testkit::{Fixture, GixFixture};

use crate::{
    META, Observer, UncheckedMerge, open_git,
    transaction::{create, operation},
};

const TY: EntityType = EntityType::Task;

#[test]
fn fast_forward_moves_only_the_ref_to_the_existing_commit() {
    let repo = GixFixture::new();
    let backend = repo.open();
    let store = initialized(repo.open());
    let (old, task) = write(&store, None, create());
    let (remote, _) = write(&store, Some(task.entity()), body("remote"));
    reset(&backend, remote, old);
    let lock = store.lock(|_| {}).unwrap();
    let mut moved = Observer(Vec::new());

    let result = lock
        .integrate(
            remote,
            &mut UncheckedMerge,
            &mut moved,
            &mut Default::default(),
        )
        .unwrap();

    let Integration::FastForwarded(receipt) = result else {
        panic!("expected fast-forward, got {result:?}");
    };
    assert_eq!(receipt.old, old);
    assert_eq!(receipt.new, remote);
    assert_eq!(store.tip().unwrap(), remote);
    assert_eq!(moved.0, [(Some(old), remote, None)]);
}

#[test]
fn a_fast_forward_reads_no_history_below_where_the_refs_part() {
    let repo = GixFixture::new();
    let backend = repo.open();
    let store = initialized(repo.open());
    let (first, task) = write(&store, None, create());
    let id = task.entity();
    for number in 0..8 {
        write(&store, Some(id), body(&number.to_string()));
    }
    let (old, _) = write(&store, Some(id), body("local"));
    let (remote, _) = write(&store, Some(id), body("remote"));
    reset(&backend, remote, old);
    let first = first.to_string();
    std::fs::remove_file(
        repo.path()
            .join("objects")
            .join(&first[..2])
            .join(&first[2..]),
    )
    .unwrap();
    let store = Store::open(repo.open()).unwrap();
    let lock = store.lock(|_| {}).unwrap();

    let result = lock
        .integrate(
            remote,
            &mut UncheckedMerge,
            &mut Observer(Vec::new()),
            &mut Default::default(),
        )
        .unwrap();

    assert!(
        matches!(result, Integration::FastForwarded(_)),
        "{result:?}"
    );
}

/// A commit on `parent` whose tree also holds a log that isn't one.
fn with_a_damaged_log(backend: &Git, parent: Option<ObjectId>) -> ObjectId {
    let guard = backend.lock(|_| {}).unwrap();
    let entry = |name: &str, mode, id| trail_backend_gix::Entry {
        name: name.as_bytes().to_vec(),
        mode,
        id,
    };
    let blob = backend.write_blob(&guard, b"not a change\n").unwrap();
    let chunk = entry(
        "0000000000001-0000000000000000",
        trail_backend_gix::BLOB_MODE,
        blob,
    );
    let directory = |name: &str, entries: Vec<trail_backend_gix::Entry>| {
        let tree = backend.write_tree(&guard, entries).unwrap();
        entry(name, trail_backend_gix::TREE_MODE, tree)
    };
    let mut types = parent.map_or_else(Vec::new, |parent| {
        backend.tree(backend.commit(parent).unwrap().tree).unwrap()
    });
    let mut shards = types
        .iter()
        .position(|entry| entry.name == b"task")
        .map_or_else(Vec::new, |position| {
            backend.tree(types.remove(position).id).unwrap()
        });
    // The ids of the parent's tasks are random, so the damaged one gets a first
    // shard that none of them uses.
    let letter = "zyxwvtsrqp"
        .chars()
        .map(String::from)
        .find(|letter| shards.iter().all(|shard| shard.name != letter.as_bytes()))
        .unwrap();
    let entity = format!("{letter}{letter}{}", "0".repeat(50));
    shards.push(directory(
        &letter,
        vec![directory(&letter, vec![directory(&entity, vec![chunk])])],
    ));
    shards.sort_by(|a, b| a.name.cmp(&b.name));
    types.push(directory("task", shards));
    let root = backend.write_tree(&guard, types).unwrap();
    let commit = trail_backend_gix::Commit {
        tree: root,
        parents: parent.into_iter().collect(),
    };
    backend.write_commit(&guard, commit, &META).unwrap()
}

#[test]
fn a_commit_with_a_damaged_log_is_not_fast_forwarded_to() {
    let repo = GixFixture::new();
    let backend = repo.open();
    let store = initialized(repo.open());
    let (local, _) = write(&store, None, create());
    let ahead = with_a_damaged_log(&backend, Some(local));
    let lock = store.lock(|_| {}).unwrap();

    let result = lock.integrate(
        ahead,
        &mut UncheckedMerge,
        &mut Observer(Vec::new()),
        &mut Default::default(),
    );

    assert!(
        matches!(result, Err(trail_store::Error::InvalidLog { .. })),
        "{result:?}"
    );
    assert_eq!(store.tip().unwrap(), local);
}

#[test]
fn a_merge_does_not_bring_in_a_damaged_log_that_only_the_remote_holds() {
    let repo = GixFixture::new();
    let backend = repo.open();
    let store = initialized(repo.open());
    let (base, _) = write(&store, None, create());
    let remote = with_a_damaged_log(&backend, Some(base));
    let (local, _) = write(&store, None, create());
    let lock = store.lock(|_| {}).unwrap();

    let result = lock.integrate(
        remote,
        &mut UncheckedMerge,
        &mut Observer(Vec::new()),
        &mut Default::default(),
    );

    assert!(
        matches!(result, Err(trail_store::Error::InvalidLog { .. })),
        "{result:?}"
    );
    assert_eq!(store.tip().unwrap(), local);
}

#[test]
fn a_merge_checks_shard_layout_even_where_the_two_trees_agree() {
    use trail_backend_gix::{BLOB_MODE, Commit, CommitMeta, Entry, TREE_MODE};

    let repo = GixFixture::new();
    let backend = repo.open();
    let store = initialized(repo.open());
    let base = store.tip().unwrap();
    let guard = backend.lock(|_| {}).unwrap();
    let blob = backend.write_blob(&guard, b"not a shard").unwrap();
    let malformed = backend
        .write_tree(
            &guard,
            vec![Entry {
                name: b"0".to_vec(),
                mode: BLOB_MODE,
                id: blob,
            }],
        )
        .unwrap();
    let mut entries = backend.tree(backend.commit(base).unwrap().tree).unwrap();
    entries.push(Entry {
        name: b"identity".to_vec(),
        mode: TREE_MODE,
        id: malformed,
    });
    let tree = backend.write_tree(&guard, entries).unwrap();
    let [local, remote] = ["local", "remote"].map(|message| {
        backend
            .write_commit(
                &guard,
                Commit {
                    tree,
                    parents: vec![base],
                },
                &CommitMeta { message, ..META },
            )
            .unwrap()
    });
    drop(guard);
    reset(&backend, base, local);
    let lock = store.lock(|_| {}).unwrap();

    let result = lock.integrate(
        remote,
        &mut UncheckedMerge,
        &mut (),
        &mut Default::default(),
    );

    assert!(
        matches!(result, Err(trail_store::Error::TreeMode { tree, .. }) if tree == malformed),
        "{result:?}"
    );
    assert_eq!(store.tip().unwrap(), local);
}

#[test]
fn equal_or_older_tracking_tips_leave_the_local_ref_alone() {
    let repo = GixFixture::new();
    let store = initialized(repo.open());
    let (older, task) = write(&store, None, create());
    let (local, _) = write(&store, Some(task.entity()), body("local"));
    let lock = store.lock(|_| {}).unwrap();
    let mut moved = Observer(Vec::new());

    for tracking in [local, older] {
        let result = lock
            .integrate(
                tracking,
                &mut UncheckedMerge,
                &mut moved,
                &mut Default::default(),
            )
            .unwrap();
        assert!(matches!(result, Integration::Unchanged), "{result:?}");
        assert_eq!(store.tip().unwrap(), local);
    }
    assert!(moved.0.is_empty());
}

#[test]
fn a_merge_reuses_a_chunk_even_when_it_has_no_index_tree() {
    use std::{
        fs::File,
        time::{Duration, UNIX_EPOCH},
    };

    let fixture = Fixture::new();
    let path = fixture.git_repo("repo");
    let backend = open_git(&path);
    let store = initialized(open_git(&path));
    let (_, task) = write(&store, None, create());
    let id = task.entity();
    let (base, _) = write(&store, Some(id), body(&"x".repeat(65_536)));
    let (remote, _) = write(&store, Some(id), body("remote"));
    reset(&backend, remote, base);
    write(&store, Some(id), body("local"));
    let objects = fixture
        .git(&path, &["ls-tree", "-r", &base.to_string()])
        .stdout;
    let first = std::str::from_utf8(&objects)
        .unwrap()
        .lines()
        .next()
        .unwrap();
    let blob = first.split_whitespace().nth(2).unwrap();
    let file = path.join(".git/objects").join(&blob[..2]).join(&blob[2..]);
    let timestamp = UNIX_EPOCH + Duration::from_secs(123);
    File::open(&file).unwrap().set_modified(timestamp).unwrap();
    let lock = store.lock(|_| {}).unwrap();

    let integrated = lock
        .integrate(
            remote,
            &mut UncheckedMerge,
            &mut (),
            &mut Default::default(),
        )
        .unwrap();
    let receipt = commit(integrated, &mut ());

    let merged = fixture
        .git(&path, &["ls-tree", "-r", &receipt.new.to_string()])
        .stdout;
    assert!(std::str::from_utf8(&merged).unwrap().contains(blob));
    assert_eq!(file.metadata().unwrap().modified().unwrap(), timestamp);
}

#[test]
fn a_merge_reuses_existing_history_parts_and_index_trees() {
    use std::{
        fs::File,
        time::{Duration, UNIX_EPOCH},
    };

    let fixture = Fixture::new();
    let path = fixture.git_repo("repo");
    fixture.git(&path, &["config", "trail.durability", "off"]);
    let backend = open_git(&path);
    let store = initialized(open_git(&path));
    let (_, task) = write(&store, None, create());
    let id = task.entity();
    let base = {
        let mut lock = store.lock(|_| {}).unwrap();
        let mut txn = lock.txn().unwrap();
        txn.append(TY, Some(id), vec![body(&"x".repeat(65_536)); 130])
            .unwrap();
        txn.commit(&META).unwrap().confirm(&mut ()).unwrap().new
    };
    let (remote, theirs) = write(&store, Some(id), body("remote"));
    reset(&backend, remote, base);
    let (_, ours) = write(&store, Some(id), body("local"));
    let objects = fixture.git(&path, &["ls-tree", "-rt", DATA_REF]).stdout;
    let objects = std::str::from_utf8(&objects).unwrap();
    let timestamp = UNIX_EPOCH + Duration::from_secs(123);
    let old_objects = ["tree", "blob"].map(|kind| {
        let head = objects
            .lines()
            .find_map(|line| {
                let (head, name) = line.split_once('\t').unwrap();
                let mut fields = head.split(' ');
                let actual = fields.nth(1).unwrap();
                (actual == kind && name.split('/').count() >= 5).then(|| fields.next().unwrap())
            })
            .unwrap();
        let file = path.join(".git/objects").join(&head[..2]).join(&head[2..]);
        let disk = File::open(&file).unwrap();
        disk.set_modified(timestamp).unwrap();
        file
    });
    let lock = store.lock(|_| {}).unwrap();

    let integrated = lock
        .integrate(
            remote,
            &mut UncheckedMerge,
            &mut (),
            &mut Default::default(),
        )
        .unwrap();
    commit(integrated, &mut ());

    for object in old_objects {
        assert_eq!(
            object.metadata().unwrap().modified().unwrap(),
            timestamp,
            "{} was written again",
            object.display()
        );
    }
    let log = store.snapshot().unwrap().log(TY, id).unwrap().unwrap();
    assert!(log.records.iter().any(|record| record == &ours));
    assert!(log.records.iter().any(|record| record == &theirs));
}

#[test]
fn divergence_builds_a_two_parent_commit_with_a_verbatim_union() {
    let repo = GixFixture::new();
    let backend = repo.open();
    let store = initialized(repo.open());
    let (base, task) = write(&store, None, create());
    let id = task.entity();
    let (_, theirs) = write(&store, Some(id), body("remote"));
    let (remote, remote_only) = write(&store, None, create());
    reset(&backend, remote, base);
    let (_, ours) = write(&store, Some(id), body("local"));
    let (local, local_only) = write(&store, None, create());
    let mut moved = Observer(Vec::new());
    let lock = store.lock(|_| {}).unwrap();

    let integrated = lock
        .integrate(
            remote,
            &mut UncheckedMerge,
            &mut moved,
            &mut Default::default(),
        )
        .unwrap();
    assert_eq!(store.tip().unwrap(), local);
    assert!(moved.0.is_empty());

    let receipt = commit(integrated, &mut moved);
    assert_eq!(
        backend.commit(receipt.new).unwrap().parents,
        [local, remote]
    );
    assert_eq!(store.tip().unwrap(), receipt.new);
    assert_eq!(moved.0, [(Some(local), receipt.new, None)]);
    let snapshot = store.snapshot().unwrap();
    let mut records = [task, ours, theirs];
    records.sort_by_key(|record| (record.lamport(), record.id()));
    assert!(
        snapshot
            .log(TY, id)
            .unwrap()
            .unwrap()
            .records
            .iter()
            .eq(&records)
    );
    for (tip, only) in [(remote, remote_only), (local, local_only)] {
        let entity = only.entity();
        assert_eq!(
            log_tree(&backend, receipt.new, entity),
            log_tree(&backend, tip, entity)
        );
    }
}

#[test]
fn two_sides_editing_different_entities_keep_their_original_log_trees() {
    let repo = GixFixture::new();
    let backend = repo.open();
    let store = initialized(repo.open());
    let (_, first) = write(&store, None, create());
    let (base, second) = write(&store, None, create());
    let (remote, _) = write(&store, Some(first.entity()), body("remote"));
    reset(&backend, remote, base);
    let (local, _) = write(&store, Some(second.entity()), body("local"));
    let lock = store.lock(|_| {}).unwrap();

    let integrated = lock
        .integrate(
            remote,
            &mut NoTwoSidedLogs,
            &mut (),
            &mut Default::default(),
        )
        .unwrap();
    commit(integrated, &mut ());

    let merged = store.tip().unwrap();
    for (commit, id) in [(remote, first.entity()), (local, second.entity())] {
        assert_eq!(
            log_tree(&backend, merged, id),
            log_tree(&backend, commit, id)
        );
    }
}

struct NoTwoSidedLogs;

impl MergeObserver for NoTwoSidedLogs {
    type Error = std::convert::Infallible;

    fn check(
        &mut self,
        _: &trail_store::Snapshot<'_>,
        _: EntityType,
        _: &StoredLog,
    ) -> Result<(), Self::Error> {
        Ok(())
    }

    fn augment(&mut self, _: &Store, _: MergeLog<'_>) -> Result<Vec<Record>, Self::Error> {
        panic!("neither log was changed on both sides");
    }
}

#[test]
fn integration_refuses_a_different_config_even_in_a_descendant() {
    let repo = GixFixture::new();
    let backend = repo.open();
    let store = initialized(repo.open());
    let before = store.tip().unwrap();
    let other = {
        use trail_backend_gix::{BLOB_MODE, Commit, Entry};
        let guard = backend.lock(|_| {}).unwrap();
        let config = trail_config::Config {
            store: trail_nonce::Nonce::generate().unwrap(),
        };
        let id = backend.write_blob(&guard, config.encode()).unwrap();
        let tree = backend
            .write_tree(
                &guard,
                vec![Entry {
                    name: trail_config::FILE_NAME.to_vec(),
                    mode: BLOB_MODE,
                    id,
                }],
            )
            .unwrap();
        backend
            .write_commit(
                &guard,
                Commit {
                    tree,
                    parents: vec![before],
                },
                &META,
            )
            .unwrap()
    };
    let lock = store.lock(|_| {}).unwrap();
    let mut moved = Observer::default();

    let result = lock.integrate(
        other,
        &mut UncheckedMerge,
        &mut moved,
        &mut Default::default(),
    );

    assert!(
        matches!(result, Err(trail_store::Error::MergeConfig)),
        "{result:?}"
    );
    assert!(moved.0.is_empty());
    assert_eq!(store.tip().unwrap(), before);
}

#[test]
fn independent_histories_keep_both_sides_without_a_common_parent() {
    let fixture = Fixture::new();
    let path = fixture.git_repo("repo");
    let store = initialized(open_git(&path));
    let root = store.tip().unwrap();
    let (remote, theirs) = write(&store, None, create());
    let backend = open_git(&path);
    let other_root = {
        let guard = backend.lock(|_| {}).unwrap();
        let root = backend.commit(root).unwrap();
        backend
            .write_commit(
                &guard,
                root,
                &trail_backend_gix::CommitMeta {
                    message: "A second root with the same config",
                    ..META
                },
            )
            .unwrap()
    };
    reset(&backend, remote, other_root);
    let (local, ours) = write(&store, None, create());
    assert_eq!(backend.merge_base(local, remote).unwrap(), None);
    let lock = store.lock(|_| {}).unwrap();

    let integrated = lock
        .integrate(
            remote,
            &mut UncheckedMerge,
            &mut (),
            &mut Default::default(),
        )
        .unwrap();

    let receipt = commit(integrated, &mut ());
    assert_eq!(
        backend.commit(receipt.new).unwrap().parents,
        [local, remote]
    );
    let snapshot = store.snapshot().unwrap();
    for task in [ours, theirs] {
        let log = snapshot.log(TY, task.entity()).unwrap().unwrap();
        assert!(log.records.iter().eq([&task]));
    }
}

#[test]
fn a_merge_passes_the_two_sides_to_the_observer_and_keeps_its_records() {
    let repo = GixFixture::new();
    let backend = repo.open();
    let store = initialized(repo.open());
    let (base, task) = write(&store, None, create());
    let id = task.entity();
    let (remote, theirs) = write(&store, Some(id), body("remote"));
    reset(&backend, remote, base);
    let (local, ours) = write(&store, Some(id), body("local"));
    let conflict = conflict(&task, [&ours, &theirs]);
    let added = [ours.id(), theirs.id()];
    let mut observer = ObserveOne {
        tips: [local, remote],
        added,
        conflict: conflict.clone(),
    };
    let locked = store.lock(|_| {}).unwrap();

    let integrated = locked
        .integrate(remote, &mut observer, &mut (), &mut Default::default())
        .unwrap();
    commit(integrated, &mut ());

    let records = store
        .snapshot()
        .unwrap()
        .logs(TY)
        .unwrap()
        .pop()
        .unwrap()
        .records;
    assert_eq!(records.last(), &conflict);
}

#[test]
fn an_observer_refusal_leaves_the_ref_and_object_store_unchanged() {
    let fixture = Fixture::new();
    let path = fixture.git_repo("repo");
    let backend = open_git(&path);
    let store = initialized(open_git(&path));
    let (_, first) = write(&store, None, create());
    let (base, second) = write(&store, None, create());
    let ids = [first.entity(), second.entity()];
    let branch = |value| ids.map(|id| write(&store, Some(id), body(value)).0)[1];
    let remote = branch("theirs");
    reset(&backend, remote, base);
    let local = branch("ours");
    let objects = || {
        fixture
            .git(
                &path,
                &[
                    "cat-file",
                    "--batch-all-objects",
                    "--batch-check=%(objectname)",
                ],
            )
            .stdout
    };
    let before = objects();
    let lock = store.lock(|_| {}).unwrap();
    let mut observer = RefuseSecond(0);

    let result = lock.integrate(remote, &mut observer, &mut (), &mut Default::default());

    let Err(trail_store::Error::MergeObserver { source, .. }) = result else {
        panic!("the observer's refusal should stop the whole ref: {result:?}");
    };
    assert_eq!(observer.0, 2);
    assert_eq!(source.to_string(), "Refused by test observer");
    assert_eq!(store.tip().unwrap(), local);
    assert_eq!(objects(), before);
}

/// Refuses every log that it is asked to judge.
struct RefuseBrought;

impl MergeObserver for RefuseBrought {
    type Error = Refused;

    fn check(
        &mut self,
        _: &trail_store::Snapshot<'_>,
        _: EntityType,
        _: &StoredLog,
    ) -> Result<(), Self::Error> {
        Err(Refused)
    }

    fn augment(&mut self, _: &Store, _: MergeLog<'_>) -> Result<Vec<Record>, Self::Error> {
        panic!("a refused log is combined with nothing");
    }
}

#[test]
fn the_brought_log_of_an_item_changed_on_both_sides_is_judged_before_it_is_combined() {
    let repo = GixFixture::new();
    let backend = repo.open();
    let store = initialized(repo.open());
    let (base, task) = write(&store, None, create());
    let id = task.entity();
    let (remote, _) = write(&store, Some(id), body("remote"));
    reset(&backend, remote, base);
    let (local, _) = write(&store, Some(id), body("local"));
    let lock = store.lock(|_| {}).unwrap();

    let result = lock.integrate(remote, &mut RefuseBrought, &mut (), &mut Default::default());

    let Err(trail_store::Error::BroughtLog { entity, .. }) = result else {
        panic!("the brought log should be refused: {result:?}");
    };
    assert_eq!(entity, id);
    assert_eq!(store.tip().unwrap(), local);
}

struct RefuseSecond(usize);

#[derive(Debug, thiserror::Error)]
#[error("Refused by test observer")]
struct Refused;

impl Recover for Refused {
    fn recovery(&self) -> Option<Recovery> {
        None
    }
}

impl MergeObserver for RefuseSecond {
    type Error = Refused;

    fn check(
        &mut self,
        _: &trail_store::Snapshot<'_>,
        _: EntityType,
        _: &StoredLog,
    ) -> Result<(), Self::Error> {
        Ok(())
    }

    fn augment(&mut self, _: &Store, _: MergeLog<'_>) -> Result<Vec<Record>, Self::Error> {
        self.0 += 1;
        if self.0 == 2 {
            return Err(Refused);
        }
        Ok(Vec::new())
    }
}

struct ObserveOne {
    tips: [ObjectId; 2],
    added: [trail_id::OpId; 2],
    conflict: Record,
}

impl MergeObserver for ObserveOne {
    type Error = std::convert::Infallible;

    fn check(
        &mut self,
        _: &trail_store::Snapshot<'_>,
        _: EntityType,
        _: &StoredLog,
    ) -> Result<(), Self::Error> {
        Ok(())
    }

    fn augment(&mut self, _: &Store, log: MergeLog<'_>) -> Result<Vec<Record>, Self::Error> {
        assert_eq!(log.entity_type, TY);
        assert_eq!(log.tips, self.tips);
        assert_eq!(log.entity, self.conflict.entity());
        assert_eq!(log.records.iter().len(), 3);
        for (actual, expected) in log.added.into_iter().zip(self.added) {
            assert_eq!(actual.iter().copied().collect::<Vec<_>>(), [expected]);
        }
        Ok(vec![self.conflict.clone()])
    }
}

fn conflict(base: &Record, sides: [&Record; 2]) -> Record {
    let id = base.entity();
    let base_id = base.id();
    let mut parent_ids = sides.map(Record::id);
    parent_ids.sort_unstable();
    let [a, b] = parent_ids;
    let payload = format!(
        r#"{{"kind":"concurrent","metadata":{{"base":"{base_id}"}},"parents":["{a}","{b}"],"targets":[{{"entity":"{id}","part":"body"}}]}}"#
    );
    Operation::new(
        TY,
        OpKind::Conflict,
        Subject::Change(id),
        Origin::Merge,
        OperationData {
            lamport: (sides.iter().map(|entry| entry.lamport()).max().unwrap() + 1)
                .try_into()
                .unwrap(),
            resolves: Default::default(),
            ts: 1000_u64.try_into().unwrap(),
            payload: CanonicalObject::from_bytes(payload.as_bytes()).unwrap(),
        },
    )
    .unwrap()
    .encode()
    .unwrap()
}

/// Commits the merge of a ref that diverged.
fn commit(integrated: Integration<'_>, moved: &mut dyn RefObserver) -> Receipt {
    let Integration::Diverged(merge) = integrated else {
        panic!("expected a divergence, got {integrated:?}");
    };
    merge.commit(&author(), moved).unwrap()
}

fn author() -> MergeAuthor {
    MergeAuthor {
        name: META.name.to_owned(),
        email: META.email.to_owned(),
        seconds: META.seconds,
    }
}

fn reset(backend: &Git, old: ObjectId, tip: ObjectId) {
    let lock = backend.lock(|_| {}).unwrap();
    assert_eq!(
        backend.compare_and_swap(&lock, Some(old), tip).unwrap(),
        Swap::Moved
    );
}

fn body(text: &str) -> NewOperation {
    operation(
        OpKind::SetBody,
        format!(r#"{{"body":"{text}"}}"#).as_bytes(),
    )
}

fn initialized(backend: Git) -> Store {
    Store::init(backend, &META, |_| {}, &mut ()).unwrap()
}

fn write(store: &Store, entity: Option<EntityId>, op: NewOperation) -> (ObjectId, Record) {
    let mut lock = store.lock(|_| {}).unwrap();
    let mut txn = lock.txn().unwrap();
    let record = txn.append(TY, entity, vec![op]).unwrap().first().clone();
    (
        txn.commit(&META).unwrap().confirm(&mut ()).unwrap().new,
        record,
    )
}

/// The tree that holds the log of `entity` in `commit`.
fn log_tree(backend: &Git, commit: ObjectId, entity: EntityId) -> ObjectId {
    let root = backend.commit(commit).unwrap().tree;
    entity_path(TY, entity)
        .components()
        .into_iter()
        .fold(root, |tree, name| {
            let entries = backend.tree(tree).unwrap();
            let found = entries.iter().find(|entry| entry.name == name.as_bytes());
            found.unwrap().id
        })
}
