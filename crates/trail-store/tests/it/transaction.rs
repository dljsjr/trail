use std::path::Path;

use trail_backend::Backend;
use trail_backend_mem::Mem;
use trail_config::MinKeyLength;
use trail_layout::StoreRef;
use trail_op::{CanonicalObject, EntityType, Form, OpKind, Record, Source};
use trail_store::{Error, NewOperation, Store};
use trail_testkit::Fixture;

use crate::{META, Observer, open_git};

const TASKS: StoreRef = StoreRef::Entity(EntityType::Task);
const ZERO: &str = "0000000000000000000000000000000000000000000000000000";

fn create() -> NewOperation {
    let bytes = format!(
        r#"{{"fields":{{"title":"New task"}},"placement":{{"kind":"task","parent":null,"project":"{ZERO}"}}}}"#
    );
    operation(OpKind::Create, bytes.as_bytes())
}

fn operation(kind: OpKind, bytes: &[u8]) -> NewOperation {
    NewOperation {
        entity_type: EntityType::Task,
        kind,
        author: Some(ZERO.parse().unwrap()),
        ts: 1000,
        source: Source::Command,
        resolves: vec![],
        meta: None,
        payload: CanonicalObject::from_bytes(bytes).unwrap(),
    }
}

#[test]
fn the_store_assigns_times_and_distinct_nonces_to_prepared_operations() {
    let store = Store::init(
        Mem::default(),
        MinKeyLength::default(),
        &META,
        |_| {},
        &mut (),
    )
    .unwrap();
    let locked = store.lock(|_| {}).unwrap();
    let mut txn = locked.txn(EntityType::Task).unwrap();
    let change = operation(OpKind::SetBody, br#"{"body":"append"}"#);
    let first = txn.append(None, vec![create(), change.clone()]).unwrap();
    let entity = first[0].entity();
    assert_eq!(
        first.iter().map(Record::lamport).collect::<Vec<_>>(),
        [1, 2]
    );
    assert_eq!(first[1].entity(), entity);
    let next = txn.append(Some(entity), vec![change]).unwrap();
    assert_eq!(next[0].lamport(), 3);
    assert_ne!(
        txn.append(None, vec![create()]).unwrap()[0].entity(),
        entity
    );
}

#[test]
fn records_with_source_merge_have_no_nonce() {
    let store = Store::init(
        Mem::default(),
        MinKeyLength::default(),
        &META,
        |_| {},
        &mut (),
    )
    .unwrap();
    let locked = store.lock(|_| {}).unwrap();
    let mut txn = locked.txn(EntityType::Task).unwrap();
    let entity = txn.append(None, vec![create()]).unwrap()[0].entity();
    let change = NewOperation {
        author: None,
        source: Source::Merge,
        ..operation(OpKind::Resolve, br#"{"parents":[],"targets":[]}"#)
    };
    let records = txn.append(Some(entity), vec![change]).unwrap();
    let Form::Understood(op) = records[0].form() else {
        panic!("encoded an unknown envelope")
    };
    assert_eq!(op.nonce, None);
}

fn append<B: Backend>(backend: B) {
    let store = Store::init(backend, MinKeyLength::default(), &META, |_| {}, &mut ()).unwrap();
    let locked = store.lock(|_| {}).unwrap();
    let before = store.snapshot(EntityType::Task).unwrap();
    let mut stale = locked.txn(EntityType::Task).unwrap();
    stale.append(None, vec![create()]).unwrap();

    let mut observed = Observer(Vec::new());
    let mut txn = locked.txn(EntityType::Task).unwrap();
    let first = txn.append(None, vec![create()]).unwrap()[0].clone();
    let second = txn.append(None, vec![create()]).unwrap()[0].clone();
    let first_commit = txn.commit(&META, &mut observed).unwrap();
    let error = stale.commit(&META, &mut observed).unwrap_err();
    assert!(matches!(error, Error::RefMoved { .. }), "{error}");
    assert_eq!(store.tip(TASKS).unwrap(), Some(first_commit.new));
    assert!(before.logs().unwrap().is_empty());

    let old = store.snapshot(EntityType::Task).unwrap();
    let mut txn = locked.txn(EntityType::Task).unwrap();
    let updates = txn
        .append(
            Some(first.entity()),
            vec![
                operation(OpKind::SetBody, br#"{"body":"First"}"#),
                operation(OpKind::SetBody, br#"{"body":"Second"}"#),
            ],
        )
        .unwrap()
        .to_vec();
    assert_eq!(
        updates.iter().map(Record::lamport).collect::<Vec<_>>(),
        [2, 3]
    );
    let next = txn.commit(&META, &mut observed).unwrap();
    assert_eq!(next.old, Some(first_commit.new));
    assert_eq!(next.name, TASKS);
    assert_eq!(
        observed.0,
        [
            (TASKS, None, first_commit.new, 2),
            (TASKS, Some(first_commit.new), next.new, 2)
        ]
    );

    let ty = "task".parse().unwrap();
    let current = store.snapshot(EntityType::Task).unwrap();
    assert_eq!(current.tip(), Some(next.new));
    let mut records = vec![first.clone()];
    records.extend(updates);
    assert_eq!(
        current.log(&ty, first.entity()).unwrap().unwrap().records,
        records
    );
    assert_eq!(
        old.log(&ty, first.entity()).unwrap().unwrap().records,
        [first]
    );
    assert_eq!(
        current.log(&ty, second.entity()).unwrap().unwrap().records,
        [second]
    );
}

fn grows_an_index<B: Backend>(backend: B) {
    let store = Store::init(backend, MinKeyLength::default(), &META, |_| {}, &mut ()).unwrap();
    let locked = store.lock(|_| {}).unwrap();
    let payload = format!(r#"{{"body":"{}"}}"#, "a".repeat(65_536));
    let update = operation(OpKind::SetBody, payload.as_bytes());
    let mut txn = locked.txn(EntityType::Task).unwrap();
    let mut ops = vec![create()];
    ops.extend(vec![update.clone(); 30]);
    let mut expected = txn.append(None, ops).unwrap().to_vec();
    let entity = expected[0].entity();
    txn.commit(&META, &mut ()).unwrap();

    let mut txn = locked.txn(EntityType::Task).unwrap();
    expected.extend_from_slice(txn.append(Some(entity), vec![update; 101]).unwrap());
    txn.commit(&META, &mut ()).unwrap();
    let snap = store.snapshot(EntityType::Task).unwrap();
    let log = snap.log(&"task".parse().unwrap(), entity).unwrap().unwrap();
    assert_eq!(log.records, expected);
}

#[test]
fn mem_grafts_the_old_root_when_the_log_grows_an_index() {
    grows_an_index(Mem::default());
}

#[test]
fn git_grafts_the_old_root_when_the_log_grows_an_index() {
    let fixture = Fixture::new();
    let path = fixture.bare_repo("repo");
    grows_an_index(open_git(&path));
}

fn refuses_invalid_appends<B: Backend>(backend: B) {
    let store = Store::init(backend, MinKeyLength::default(), &META, |_| {}, &mut ()).unwrap();
    let locked = store.lock(|_| {}).unwrap();
    let body = operation(OpKind::SetBody, br#"{"body":"change"}"#);

    let mut txn = locked.txn(EntityType::Task).unwrap();
    assert!(matches!(txn.append(None, vec![]), Err(Error::EmptyAppend)));
    assert!(matches!(
        txn.commit(&META, &mut ()),
        Err(Error::EmptyTransaction)
    ));
    let mut txn = locked.txn(EntityType::Project).unwrap();
    assert!(matches!(
        txn.append(None, vec![create()]),
        Err(Error::WrongType { .. })
    ));
    let mut txn = locked.txn(EntityType::Task).unwrap();
    assert!(matches!(
        txn.append(None, vec![body.clone()]),
        Err(Error::CreateOrder { .. })
    ));
    assert!(matches!(
        txn.append(Some(ZERO.parse().unwrap()), vec![body]),
        Err(Error::MissingEntity(_))
    ));
    assert!(matches!(
        txn.append(None, vec![create(), create()]),
        Err(Error::CreateOrder { .. })
    ));
    let too_late = NewOperation {
        ts: u64::MAX,
        ..create()
    };
    assert!(matches!(
        txn.append(None, vec![too_late]),
        Err(Error::Encode(_))
    ));
    assert!(matches!(
        txn.commit(&META, &mut ()),
        Err(Error::EmptyTransaction)
    ));
    assert_eq!(store.tip(TASKS).unwrap(), None);
}

#[test]
fn mem_refuses_bad_operation_sequences_without_moving_the_ref() {
    refuses_invalid_appends(Mem::default());
}

#[test]
fn git_refuses_bad_operation_sequences_without_moving_the_ref() {
    let fixture = Fixture::new();
    let path = fixture.bare_repo("repo");
    refuses_invalid_appends(open_git(&path));
}

#[test]
fn mem_appends_multiple_entities_in_one_commit_and_refuses_a_stale_plan() {
    append(Mem::default());
}

#[test]
fn git_appends_multiple_entities_in_one_commit_and_refuses_a_stale_plan() {
    let fixture = Fixture::new();
    let path = fixture.git_repo("repo");
    fixture.git(&path, &["tag", "untouched"]);
    let refs = refs_except_trail(&fixture, &path);
    append(open_git(&path));
    assert_eq!(
        fixture
            .git(&path, &["rev-list", "--count", TASKS.as_str()])
            .stdout,
        b"2\n"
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
            .snapshot(EntityType::Task)
            .unwrap()
            .logs()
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
