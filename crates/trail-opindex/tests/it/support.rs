//! Histories in a real Git repository, written by the store.

use std::path::PathBuf;

use trail_backend_gix::{CommitMeta, Git, Swap};
use trail_id::EntityId;
use trail_object_id::ObjectId;
use trail_op::{
    CanonicalObject, EntityType, OpKind, Operation, OperationData, Origin, Record, Subject,
};
use trail_opindex::OpIndex;
use trail_store::{NewOperation, NewOrigin, RefObserver, Store};
use trail_testkit::Fixture;

pub const TASKS: EntityType = EntityType::Task;
const ZERO: &str = "0000000000000000000000000000000000000000000000000000";
const META: CommitMeta<'static> = CommitMeta {
    name: "Test User",
    email: "test@example.com",
    seconds: 100,
    message: "Write",
};

pub type Id = ObjectId;

pub struct History {
    pub fixture: Fixture,
    pub repository: PathBuf,
    pub store: Store,
}

impl History {
    pub fn new() -> Self {
        let fixture = Fixture::new();
        let repository = fixture.git_repo("repo");
        let store = Store::init(open(&repository), &META, |_| {}, &mut ()).unwrap();
        Self {
            fixture,
            repository,
            store,
        }
    }

    pub fn index_dir(&self) -> PathBuf {
        self.fixture.root().to_owned()
    }

    pub fn index_path(&self) -> PathBuf {
        self.fixture.root().join("opindex")
    }

    pub fn index(&self) -> OpIndex {
        OpIndex::load(self.index_dir(), |error| panic!("{error}"), &self.store).unwrap()
    }

    pub fn tip(&self) -> Id {
        self.store.tip().unwrap()
    }

    /// Creates a task in a commit of its own.
    pub fn create(&self) -> Record {
        self.write(None, &[create()], &mut ()).remove(0)
    }

    /// Writes one change for each body text, in one commit.
    pub fn change(&self, task: EntityId, bodies: &[&str]) -> Vec<Record> {
        let changes: Vec<_> = bodies.iter().map(|text| body(text)).collect();
        self.write(Some(task), &changes, &mut ())
    }

    pub fn write(
        &self,
        task: Option<EntityId>,
        changes: &[NewOperation],
        observer: &mut dyn RefObserver,
    ) -> Vec<Record> {
        let mut lock = self.store.lock(|_| {}).unwrap();
        let mut txn = lock.txn().unwrap();
        let records = txn
            .append(TASKS, task, changes.to_vec())
            .unwrap()
            .records()
            .cloned()
            .collect();
        txn.commit(&META).unwrap().confirm(observer).unwrap();
        records
    }

    /// Points the data ref at `commit`, as a rewrite of its history does.
    pub fn reset(&self, commit: Id) {
        let backend = open(&self.repository);
        let guard = backend.lock(|_| {}).unwrap();

        let old = backend.tip().unwrap();
        let swap = backend.compare_and_swap(&guard, old, commit).unwrap();
        assert_eq!(swap, Swap::Moved);
    }
}

pub fn open(repository: &std::path::Path) -> Git {
    let checked = trail_repository::open(repository).unwrap();
    let durability = trail_git_config::GitConfig::open(&checked)
        .unwrap()
        .settings()
        .unwrap()
        .durability;
    Git::open(&checked, durability).unwrap()
}

pub fn operation(kind: OpKind, payload: &str) -> NewOperation {
    NewOperation {
        kind,
        payload: CanonicalObject::from_bytes(payload.as_bytes()).unwrap(),
        origin: NewOrigin::Command(ZERO.parse().unwrap()),
        ts: 100_u64.try_into().unwrap(),
        resolves: Default::default(),
    }
}

pub fn create() -> NewOperation {
    operation(
        OpKind::Create,
        &format!(
            r#"{{"fields":{{"title":"New task"}},"placement":{{"kind":"task","project":"{ZERO}"}}}}"#
        ),
    )
}

pub fn body(text: &str) -> NewOperation {
    operation(OpKind::SetBody, &format!(r#"{{"body":"{text}"}}"#))
}

/// A record as a merge appends it: no nonce and no author, so that two merges
/// that observe the same thing append the same operation.
pub fn merge_made(task: EntityId, lamport: u64, body: &str) -> Record {
    Operation::new(
        TASKS,
        OpKind::SetBody,
        Subject::Change(task),
        Origin::Merge,
        OperationData {
            lamport: (lamport).try_into().unwrap(),
            resolves: Default::default(),
            ts: 100_u64.try_into().unwrap(),
            payload: CanonicalObject::from_bytes(format!(r#"{{"body":"{body}"}}"#).as_bytes())
                .unwrap(),
        },
    )
    .unwrap()
    .encode()
    .unwrap()
}
