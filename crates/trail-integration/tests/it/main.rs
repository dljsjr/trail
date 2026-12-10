// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(clippy::panic, clippy::unwrap_used)]

use std::path::PathBuf;

use trail_backend_gix::{CommitMeta, Git, Swap};
use trail_fsync::Durability;
use trail_id::EntityId;
use trail_integration::{Error, SyncSource, integrate};
use trail_jcs::Value;
use trail_layout::RemoteName;
use trail_object_id::ObjectId;
use trail_op::{CanonicalObject, EntityType, OpKind};
use trail_payload::{Part, encode_create, encode_set_field};
use trail_schema::{Schema, fields};
use trail_store::{MergeAuthor, NewOperation, NewOrigin, Store, Txn};
use trail_testkit::Fixture;
use trail_testkit::projection::project;

const TASKS: EntityType = EntityType::Task;
const META: CommitMeta<'static> = CommitMeta {
    name: "Test User",
    email: "test@example.com",
    seconds: 100,
    message: "Write",
};

/// A repository whose data ref and whose copy of the remote `origin` hold
/// histories of one task.
struct Histories {
    fixture: Fixture,
    repository: PathBuf,
    store: Store,
    task: EntityId,
    author: EntityId,
    base: ObjectId,
}

impl Histories {
    fn new() -> Self {
        let fixture = Fixture::new();
        let repository = fixture.git_repo("repo");
        let store = Store::init(backend(&repository), &META, |_| {}, &mut ()).unwrap();
        let draft = trail_task::Draft {
            title: "Task".parse().unwrap(),
            kind: None,
            priority: None,
            body: None,
        };
        let (base, task, author) = {
            let mut lock = store.lock(|_| {}).unwrap();
            let mut txn = lock.txn().unwrap();
            let author = append(
                &mut txn,
                EntityType::Identity,
                None,
                OpKind::Create,
                CanonicalObject::from_bytes(br#"{"fields":{"name":"Test User"}}"#).unwrap(),
                NewOrigin::CreateIdentity,
            );
            let project = append(
                &mut txn,
                EntityType::Project,
                None,
                OpKind::Create,
                CanonicalObject::from_bytes(br#"{"fields":{"key":"APP","name":"App"}}"#).unwrap(),
                NewOrigin::Command(author),
            );
            let create = draft
                .create(&Schema::format_1(), project, None, author)
                .unwrap();
            let task = append(
                &mut txn,
                TASKS,
                None,
                OpKind::Create,
                encode_create(create).unwrap(),
                NewOrigin::Command(author),
            );
            (
                txn.commit(&META).unwrap().confirm(&mut ()).unwrap().new,
                task,
                author,
            )
        };
        Self {
            fixture,
            repository,
            store,
            task,
            author,
            base,
        }
    }

    fn set_priority(&self, word: &str) -> ObjectId {
        let payload = encode_set_field(fields::PRIORITY, Value::String(word.into())).unwrap();
        let mut lock = self.store.lock(|_| {}).unwrap();
        let mut txn = lock.txn().unwrap();
        append(
            &mut txn,
            TASKS,
            Some(self.task),
            OpKind::SetField,
            payload,
            NewOrigin::Command(self.author),
        );
        txn.commit(&META).unwrap().confirm(&mut ()).unwrap().new
    }

    fn reset(&self, to: ObjectId) {
        let backend = backend(&self.repository);
        let guard = backend.lock(|_| {}).unwrap();

        let old = backend.tip().unwrap();
        assert_eq!(
            backend.compare_and_swap(&guard, old, to).unwrap(),
            Swap::Moved
        );
    }

    /// Integrates `theirs` as what a fetch brought from `origin`.
    fn integrate<E>(
        &self,
        theirs: ObjectId,
        author: impl FnMut() -> Result<MergeAuthor, E>,
    ) -> Result<usize, Error<E>> {
        let remote: RemoteName = "origin".parse().unwrap();
        let tracking = remote.tracking_ref();
        self.fixture.git(
            &self.repository,
            &["update-ref", &tracking, &theirs.to_string()],
        );
        let source = SyncSource {
            tracking: backend(&self.repository).tracking_tip(&remote).unwrap(),
            remote,
        };
        let lock = self.store.lock(|_| {}).unwrap();
        integrate(
            &lock,
            &[source],
            trail_integration::CheckedReads {
                schema: &Schema::format_1(),
                histories: &mut Default::default(),
            },
            self.fixture.root().to_owned(),
            |error| panic!("{error}"),
            &mut (),
            author,
        )
    }

    fn tip(&self) -> ObjectId {
        self.store.tip().unwrap()
    }
}

#[test]
fn the_join_holds_the_writer_lock_while_saving_the_history_index() {
    let history = Histories::new();
    let tracking = history.tip();
    history.fixture.git(
        &history.repository,
        &["update-ref", "-d", "refs/trail/data"],
    );
    let state = history.repository.join(".git/trail");
    std::fs::create_dir(state.join("opindex")).unwrap();
    let lock = std::rc::Rc::new(
        std::fs::File::options()
            .read(true)
            .write(true)
            .open(state.join("lock"))
            .unwrap(),
    );
    let reported = std::rc::Rc::new(std::cell::Cell::new(false));
    let source = SyncSource {
        remote: "origin".parse().unwrap(),
        tracking: Some(tracking),
    };

    let (store, joined) = trail_integration::open_or_join::<std::convert::Infallible>(
        backend(&history.repository),
        &source,
        trail_integration::CheckedReads {
            schema: &Schema::format_1(),
            histories: &mut Default::default(),
        },
        state,
        {
            let lock = std::rc::Rc::clone(&lock);
            let reported = std::rc::Rc::clone(&reported);
            move |_| {
                assert!(matches!(
                    lock.try_lock(),
                    Err(std::fs::TryLockError::WouldBlock)
                ));
                reported.set(true);
            }
        },
        |_| {},
    )
    .unwrap();

    assert!(joined);
    assert!(reported.get());
    assert_eq!(store.tip().unwrap(), tracking);
    lock.try_lock().unwrap();
}

fn backend(repository: &std::path::Path) -> Git {
    let checked = trail_repository::open(repository).unwrap();
    Git::open(&checked, Durability::Off).unwrap()
}

fn signature() -> MergeAuthor {
    MergeAuthor {
        name: "Test User".to_owned(),
        email: "test@example.com".to_owned(),
        seconds: 100,
    }
}

fn append(
    txn: &mut Txn<'_, '_>,
    ty: EntityType,
    entity: Option<EntityId>,
    kind: OpKind,
    payload: CanonicalObject,
    origin: NewOrigin,
) -> EntityId {
    let operation = NewOperation {
        kind,
        payload,
        origin,
        ts: 100_u64.try_into().unwrap(),
        resolves: Default::default(),
    };
    txn.append(ty, entity, vec![operation]).unwrap().entity()
}

#[test]
fn histories_that_diverged_are_merged_with_the_conflict_that_they_make() {
    let histories = Histories::new();
    let theirs = histories.set_priority("HIGH");
    histories.reset(histories.base);
    histories.set_priority("LOW");
    let mut asked = 0;

    let changed = histories
        .integrate(theirs, || {
            asked += 1;
            Ok::<_, std::convert::Infallible>(signature())
        })
        .unwrap();

    assert_eq!((changed, asked), (1, 1));
    let stored = histories.store.snapshot().unwrap();
    let records = stored.log(TASKS, histories.task).unwrap().unwrap().records;
    let log = Schema::format_1()
        .read_log(TASKS, histories.task, records)
        .unwrap();
    let open = project(log.log()).open_conflicts;
    let [conflict] = open.as_slice() else {
        panic!("{open:?}");
    };
    assert!(conflict.targets(&Part::Field(fields::PRIORITY)));
}

#[test]
fn a_history_that_only_moves_forward_asks_for_no_author() {
    let histories = Histories::new();
    let theirs = histories.set_priority("HIGH");
    histories.reset(histories.base);

    let changed = histories
        .integrate(theirs, || Err::<MergeAuthor, _>("asked"))
        .unwrap();

    assert_eq!(changed, 1);
    assert_eq!(histories.tip(), theirs);
}

#[test]
fn a_merge_without_an_author_to_sign_it_moves_no_ref() {
    let histories = Histories::new();
    let theirs = histories.set_priority("HIGH");
    histories.reset(histories.base);
    let ours = histories.set_priority("LOW");

    let error = histories
        .integrate(theirs, || Err::<MergeAuthor, _>("nobody"))
        .unwrap_err();

    assert!(matches!(error, Error::Author("nobody")), "{error}");
    assert_eq!(histories.tip(), ours);
}

#[test]
fn a_history_that_the_schema_refuses_moves_no_ref() {
    let histories = Histories::new();
    let theirs = histories.set_priority("URGENT");
    histories.reset(histories.base);

    let error = histories
        .integrate(theirs, || Ok::<_, std::convert::Infallible>(signature()))
        .unwrap_err();

    assert!(matches!(error, Error::Store(_)), "{error}");
    assert_eq!(histories.tip(), histories.base);
}
