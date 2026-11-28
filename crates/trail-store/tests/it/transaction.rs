use trail_backend::Backend;
use trail_backend_mem::Mem;
use trail_config::MinKeyLength;
use trail_id::EntityId;
use trail_layout::StoreRef;
use trail_op::{CanonicalObject, EntityType, OpKind, Operation, Record, Source};
use trail_store::{Error, Store};
use trail_testkit::Fixture;

use crate::{META, Observer, open_git};

const TASKS: StoreRef = StoreRef::Entity(EntityType::Task);
const ZERO: &str = "0000000000000000000000000000000000000000000000000000";

fn create(nonce: u32) -> Record {
    let bytes = format!(
        r#"{{"fields":{{"title":"New task"}},"placement":{{"kind":"task","parent":null,"project":"{ZERO}"}}}}"#
    );
    record(nonce, 1, None, OpKind::Create, bytes.as_bytes())
}

fn record(
    nonce: u32,
    lamport: u64,
    entity: Option<EntityId>,
    kind: OpKind,
    bytes: &[u8],
) -> Record {
    Operation {
        entity_type: EntityType::Task,
        kind,
        entity,
        lamport,
        resolves: vec![],
        nonce: Some(format!("{nonce:08}{}", "0".repeat(18)).parse().unwrap()),
        ts: 1000,
        author: Some(ZERO.parse().unwrap()),
        source: Source::Command,
        meta: None,
        payload: CanonicalObject::from_bytes(bytes).unwrap(),
    }
    .encode()
    .unwrap()
}

fn append<B: Backend>(backend: B) {
    let store = Store::init(backend, MinKeyLength::default(), &META, |_| {}, &mut ()).unwrap();
    let locked = store.lock(|_| {}).unwrap();
    let before = store.snapshot(EntityType::Task).unwrap();
    let (first, second) = (create(1), create(2));
    let mut stale = locked.txn(EntityType::Task).unwrap();
    stale.append(&[create(3)]).unwrap();

    let mut observed = Observer(Vec::new());
    let mut txn = locked.txn(EntityType::Task).unwrap();
    txn.append(std::slice::from_ref(&first)).unwrap();
    txn.append(std::slice::from_ref(&second)).unwrap();
    let first_commit = txn.commit(&META, &mut observed).unwrap();
    let error = stale.commit(&META, &mut observed).unwrap_err();
    assert!(matches!(error, Error::RefMoved { .. }), "{error}");
    assert_eq!(store.tip(TASKS).unwrap(), Some(first_commit.new));
    assert!(before.logs().unwrap().is_empty());

    let old = store.snapshot(EntityType::Task).unwrap();
    let updates = [
        record(
            4,
            2,
            Some(first.entity()),
            OpKind::SetBody,
            br#"{"body":"First"}"#,
        ),
        record(
            5,
            3,
            Some(first.entity()),
            OpKind::SetBody,
            br#"{"body":"Second"}"#,
        ),
    ];
    let mut txn = locked.txn(EntityType::Task).unwrap();
    txn.append(&updates).unwrap();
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

#[test]
fn mem_appends_multiple_entities_in_one_commit_and_refuses_a_stale_plan() {
    append(Mem::default());
}

#[test]
fn git_appends_multiple_entities_in_one_commit_and_refuses_a_stale_plan() {
    let fixture = Fixture::new();
    let path = fixture.git_repo("repo");
    append(open_git(&path));
    assert_eq!(
        fixture
            .git(&path, &["rev-list", "--count", TASKS.as_str()])
            .stdout,
        b"2\n"
    );
    assert_eq!(fixture.git(&path, &["status", "--porcelain"]).stdout, b"");
}
