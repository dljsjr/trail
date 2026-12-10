use std::path::Path;

use trail_backend_gix::Git;
use trail_layout::DATA_REF;
use trail_op::{CanonicalObject, EntityType, OpKind, Record};
use trail_store::{Error, NewOperation, NewOrigin, Store};
use trail_testkit::{Fixture, GixFixture};

use crate::{META, Observer, open_git};

const ZERO: &str = "0000000000000000000000000000000000000000000000000000";

pub(super) fn create() -> NewOperation {
    let bytes = format!(
        r#"{{"fields":{{"title":"New task"}},"placement":{{"kind":"task","project":"{ZERO}"}}}}"#
    );
    operation(OpKind::Create, bytes.as_bytes())
}

pub(super) fn operation(kind: OpKind, bytes: &[u8]) -> NewOperation {
    NewOperation {
        kind,
        origin: NewOrigin::Command(ZERO.parse().unwrap()),
        ts: 1000_u64.try_into().unwrap(),
        resolves: Default::default(),
        payload: CanonicalObject::from_bytes(bytes).unwrap(),
    }
}

#[test]
fn a_project_transaction_cannot_stage_a_task_without_its_snapshot() {
    let repo = GixFixture::new();
    let store = Store::init(repo.open(), &META, |_| {}, &mut ()).unwrap();
    let mut locked = store.lock(|_| {}).unwrap();
    let mut txn = locked.project_txn().unwrap();

    let result = txn.append(EntityType::Task, None, vec![create()]);

    assert!(matches!(result, Err(Error::TaskInProjectTransaction)));
}

#[test]
fn the_store_assigns_times_and_distinct_nonces_to_prepared_operations() {
    let repo = GixFixture::new();
    let store = Store::init(repo.open(), &META, |_| {}, &mut ()).unwrap();
    let mut locked = store.lock(|_| {}).unwrap();
    let mut txn = locked.txn().unwrap();
    let change = operation(OpKind::SetBody, br#"{"body":"append"}"#);
    let first = txn
        .append(EntityType::Task, None, vec![create(), change.clone()])
        .unwrap();
    let entity = first.entity();
    assert_eq!(
        first
            .records()
            .map(|record| (record.entity(), record.lamport()))
            .collect::<Vec<_>>(),
        [(entity, 1), (entity, 2)]
    );
    let next = txn
        .append(EntityType::Task, Some(entity), vec![change])
        .unwrap();
    assert_eq!(next.first().lamport(), 3);
    assert_ne!(
        txn.append(EntityType::Task, None, vec![create()])
            .unwrap()
            .entity(),
        entity
    );
}

#[test]
fn a_refused_batch_does_not_extend_the_staged_tail() {
    let repo = GixFixture::new();
    let store = Store::init(repo.open(), &META, |_| {}, &mut ()).unwrap();
    let mut locked = store.lock(|_| {}).unwrap();
    let mut txn = locked.txn().unwrap();
    let ty = EntityType::Task;
    let entity = txn.append(ty, None, vec![create()]).unwrap().entity();
    txn.commit(&META).unwrap().confirm(&mut ()).unwrap();
    let mut txn = locked.txn().unwrap();
    let change = operation(OpKind::SetBody, br#"{"body":"append"}"#);

    assert!(matches!(
        txn.append(ty, Some(entity), vec![change.clone(), create()]),
        Err(Error::CreateOnExistingItem(id)) if id == entity
    ));
    for lamport in [2, 3] {
        let appended = txn.append(ty, Some(entity), vec![change.clone()]).unwrap();
        assert_eq!(appended.entity(), entity);
        assert_eq!(appended.first().lamport(), lamport);
    }
    txn.commit(&META).unwrap().confirm(&mut ()).unwrap();
    let log = store.snapshot().unwrap().log(ty, entity).unwrap().unwrap();
    assert_eq!(
        log.records.iter().map(Record::lamport).collect::<Vec<_>>(),
        [1, 2, 3]
    );
}

#[test]
fn an_external_ref_advance_makes_a_pinned_transaction_stale() {
    let f = Fixture::new();
    let path = f.git_repo("repo");
    let store = Store::init(open_git(&path), &META, |_| {}, &mut ()).unwrap();
    let base = store.tip().unwrap();
    let newer = {
        let mut lock = store.lock(|_| {}).unwrap();
        let mut txn = lock.txn().unwrap();
        txn.append(EntityType::Task, None, vec![create()]).unwrap();
        txn.commit(&META).unwrap().confirm(&mut ()).unwrap().new
    };
    f.git(
        &path,
        &[
            "update-ref",
            DATA_REF,
            &base.to_string(),
            &newer.to_string(),
        ],
    );
    let mut lock = store.lock(|_| {}).unwrap();
    let mut stale = lock.txn().unwrap();
    stale
        .append(EntityType::Task, None, vec![create()])
        .unwrap();

    f.git(
        &path,
        &[
            "update-ref",
            DATA_REF,
            &newer.to_string(),
            &base.to_string(),
        ],
    );
    let Err(error) = stale.commit(&META) else {
        panic!("a stale plan must not publish");
    };

    assert!(matches!(
        error, Error::RefMoved { expected: Some(old), actual: Some(new) } if old == base && new == newer
    ));
    assert_eq!(store.tip().unwrap(), newer);
}

fn append(backend: Git) {
    let store = Store::init(backend, &META, |_| {}, &mut ()).unwrap();
    let mut locked = store.lock(|_| {}).unwrap();
    let before = store.snapshot().unwrap();
    let mut observed = Observer(Vec::new());
    let mut txn = locked.txn().unwrap();
    let first = txn
        .append(EntityType::Task, None, vec![create()])
        .unwrap()
        .first()
        .clone();
    let second = txn
        .append(EntityType::Task, None, vec![create()])
        .unwrap()
        .first()
        .clone();
    let first_commit = txn.commit(&META).unwrap().confirm(&mut observed).unwrap();
    assert_eq!(store.tip().unwrap(), first_commit.new);
    assert!(before.logs(EntityType::Task).unwrap().is_empty());

    let old = store.snapshot().unwrap();
    let mut txn = locked.txn().unwrap();
    let updates = txn
        .append(
            EntityType::Task,
            Some(first.entity()),
            vec![
                operation(OpKind::SetBody, br#"{"body":"First"}"#),
                operation(OpKind::SetBody, br#"{"body":"Second"}"#),
            ],
        )
        .unwrap()
        .records()
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(
        updates.iter().map(Record::lamport).collect::<Vec<_>>(),
        [2, 3]
    );
    let next = txn.commit(&META).unwrap().confirm(&mut observed).unwrap();
    assert_eq!(next.old, first_commit.new);
    assert_eq!(
        observed.0,
        [
            (Some(before.tip()), first_commit.new, Some(2)),
            (Some(first_commit.new), next.new, Some(2))
        ]
    );
    let current = store.snapshot().unwrap();
    assert_eq!(current.tip(), next.new);
    let mut records = vec![first.clone()];
    records.extend(updates);
    assert_eq!(
        current
            .log(EntityType::Task, first.entity())
            .unwrap()
            .unwrap()
            .records
            .into_vec(),
        records
    );
    assert_eq!(
        old.log(EntityType::Task, first.entity())
            .unwrap()
            .unwrap()
            .records
            .into_vec(),
        [first]
    );
    assert_eq!(
        current
            .log(EntityType::Task, second.entity())
            .unwrap()
            .unwrap()
            .records
            .into_vec(),
        [second]
    );
}

fn grows_an_index(backend: Git) {
    let store = Store::init(backend, &META, |_| {}, &mut ()).unwrap();
    let mut locked = store.lock(|_| {}).unwrap();
    let payload = format!(r#"{{"body":"{}"}}"#, "a".repeat(65_536));
    let update = operation(OpKind::SetBody, payload.as_bytes());
    let mut txn = locked.txn().unwrap();
    let mut ops = vec![create()];
    ops.extend(vec![update.clone(); 30]);
    let created = txn.append(EntityType::Task, None, ops).unwrap();
    let entity = created.entity();
    let mut expected = created.records().cloned().collect::<Vec<_>>();
    txn.commit(&META).unwrap().confirm(&mut ()).unwrap();

    let mut txn = locked.txn().unwrap();
    expected.extend(
        txn.append(EntityType::Task, Some(entity), vec![update; 101])
            .unwrap()
            .records()
            .cloned(),
    );
    txn.commit(&META).unwrap().confirm(&mut ()).unwrap();
    let snap = store.snapshot().unwrap();
    let log = snap.log(EntityType::Task, entity).unwrap().unwrap();
    assert_eq!(log.records.into_vec(), expected);
}

#[test]
fn git_grafts_the_old_root_when_the_log_grows_an_index() {
    let fixture = Fixture::new();
    let path = fixture.bare_repo("repo");
    grows_an_index(open_git(&path));
}

fn refuses_invalid_appends(backend: Git) {
    let store = Store::init(backend, &META, |_| {}, &mut ()).unwrap();
    let mut locked = store.lock(|_| {}).unwrap();
    let body = operation(OpKind::SetBody, br#"{"body":"change"}"#);

    let mut txn = locked.txn().unwrap();
    assert!(matches!(
        txn.append(EntityType::Task, None, vec![]),
        Err(Error::EmptyAppend)
    ));
    assert!(matches!(txn.commit(&META), Err(Error::EmptyTransaction)));
    let mut txn = locked.txn().unwrap();
    assert!(matches!(
        txn.append(EntityType::Task, None, vec![body.clone()]),
        Err(Error::ChangeWithoutItem(_))
    ));
    assert!(matches!(
        txn.append(EntityType::Task, Some(ZERO.parse().unwrap()), vec![body]),
        Err(Error::MissingEntity(_))
    ));
    assert!(matches!(
        txn.append(EntityType::Task, None, vec![create(), create()]),
        Err(Error::CreateOnExistingItem(_))
    ));
    assert!(matches!(txn.commit(&META), Err(Error::EmptyTransaction)));
    assert!(
        store
            .snapshot()
            .unwrap()
            .logs(EntityType::Task)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn git_refuses_bad_operation_sequences_without_moving_the_ref() {
    let fixture = Fixture::new();
    let path = fixture.bare_repo("repo");
    refuses_invalid_appends(open_git(&path));
}

#[test]
fn git_appends_multiple_entities_in_one_commit() {
    let fixture = Fixture::new();
    let path = fixture.git_repo("repo");
    fixture.git(&path, &["tag", "untouched"]);
    let refs = refs_except_trail(&fixture, &path);
    append(open_git(&path));
    assert_eq!(
        fixture
            .git(&path, &["rev-list", "--count", DATA_REF])
            .stdout,
        b"3\n"
    );
    assert_eq!(fixture.git(&path, &["status", "--porcelain"]).stdout, b"");
    assert_eq!(refs_except_trail(&fixture, &path), refs);
}

#[test]
fn git_worktree_writes_the_common_refs_without_reflogs() {
    let fixture = Fixture::new();
    let path = fixture.git_repo("repo");
    fixture.git(&path, &["config", "core.logAllRefUpdates", "always"]);
    let worktree = fixture.git_worktree(&path, "second");
    let refs = refs_except_trail(&fixture, &path);
    append(open_git(&worktree));
    let store = Store::open(open_git(&path)).unwrap();
    assert_eq!(
        store
            .snapshot()
            .unwrap()
            .logs(EntityType::Task)
            .unwrap()
            .len(),
        2
    );
    assert!(path.join(".git/trail/lock").is_file());
    assert!(!path.join(".git/logs/refs/trail").exists());
    assert_eq!(refs_except_trail(&fixture, &path), refs);
}

fn refs_except_trail(fixture: &Fixture, path: &Path) -> Vec<Vec<u8>> {
    fixture
        .git(path, &["for-each-ref", "--format=%(refname) %(objectname)"])
        .stdout
        .split(|&byte| byte == b'\n')
        .filter(|line| !line.starts_with(b"refs/trail/"))
        .map(<[u8]>::to_vec)
        .collect()
}
