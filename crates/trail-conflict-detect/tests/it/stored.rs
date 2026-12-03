//! Detection as a merge of the store runs it, with causality from the
//! operation index over a Git repository's histories.

use std::{convert::Infallible, path::PathBuf};

use trail_backend::{Backend, CommitMeta, Swap};
use trail_backend_gix::Git;
use trail_config::MinKeyLength;
use trail_conflict_detect::detect;
use trail_fsync::Durability;
use trail_layout::StoreRef;
use trail_log::Log;
use trail_op::{CanonicalObject, EntityType, OpKind, Record, Source};
use trail_opindex::OpIndex;
use trail_payload::{ConflictKind, Part};
use trail_projection::project;
use trail_store::{Integration, MergeAuthor, MergeLog, MergeObserver, NewOperation, Store};
use trail_testkit::Fixture;

const TASKS: EntityType = EntityType::Task;
const ZERO: &str = "0000000000000000000000000000000000000000000000000000";
const META: CommitMeta<'static> = CommitMeta {
    name: "Test User",
    email: "test@example.com",
    seconds: 100,
    message: "Write",
};

type Id = <Git as Backend>::Id;

struct Detect {
    index: PathBuf,
}

impl MergeObserver<Git> for Detect {
    type Error = Infallible;

    fn augment(
        &mut self,
        store: &Store<Git>,
        log: MergeLog<'_, Id>,
    ) -> Result<Vec<Record>, Self::Error> {
        let merged = Log::new(log.entity_type, log.records.to_vec()).unwrap();
        let mut index =
            OpIndex::load(self.index.clone(), |error| panic!("{error}"), store).unwrap();
        let history = index.causality(store, log.ref_type, log.tips).unwrap();
        Ok(detect(&merged, log.added, &history).unwrap())
    }
}

fn backend(repository: &std::path::Path) -> Git {
    let checked = trail_repo_check::check(trail_discover::discover(repository).unwrap()).unwrap();
    Git::open(&checked, Durability::Off).unwrap()
}

/// Commits `changes` to the task `entity`, or to a new one, and gives the
/// tasks ref's new tip and the entity.
fn write(
    store: &Store<Git>,
    entity: Option<trail_id::EntityId>,
    kind: OpKind,
    payload: &str,
) -> (Id, trail_id::EntityId) {
    let locked = store.lock(|_| {}).unwrap();
    let mut txn = locked.txn(TASKS).unwrap();
    let change = NewOperation {
        entity_type: TASKS,
        kind,
        payload: CanonicalObject::from_bytes(payload.as_bytes()).unwrap(),
        author: Some(ZERO.parse().unwrap()),
        source: Source::Command,
        ts: 100,
        resolves: vec![],
        meta: None,
    };
    let entity = txn.append(entity, vec![change]).unwrap()[0].entity();
    (txn.commit(&META, &mut ()).unwrap().new, entity)
}

fn reset(repository: &std::path::Path, to: Id) {
    let backend = backend(repository);
    let guard = backend.lock(|_| {}).unwrap();
    let name = StoreRef::Entity(TASKS);
    let old = backend.tip(name).unwrap();
    let swap = backend.compare_and_swap(&guard, name, old, to).unwrap();
    assert_eq!(swap, Swap::Moved);
}

#[test]
fn a_merge_of_two_git_histories_records_their_conflict() {
    let fixture = Fixture::new();
    let repository = fixture.git_repo("repo");
    let store = Store::init(
        backend(&repository),
        MinKeyLength::default(),
        &META,
        |_| {},
        &mut (),
    )
    .unwrap();
    let create = format!(
        r#"{{"fields":{{"status":"todo","title":"T"}},"placement":{{"kind":"TASK","parent":null,"project":"{ZERO}"}}}}"#
    );
    let (base, task) = write(&store, None, OpKind::Create, &create);
    let status = |value: &str| format!(r#"{{"field":"status","value":"{value}"}}"#);
    let (theirs, _) = write(&store, Some(task), OpKind::SetField, &status("doing"));
    reset(&repository, base);
    write(&store, Some(task), OpKind::SetField, &status("done"));
    let mut observer = Detect {
        index: fixture.root().join("opindex"),
    };

    let locked = store.lock(|_| {}).unwrap();
    let author = || {
        Ok(MergeAuthor {
            name: "Test User".to_owned(),
            email: "test@example.com".to_owned(),
            seconds: 100,
        })
    };
    let integrated = locked
        .integrate(TASKS, Some(theirs), author, &mut observer, &mut ())
        .unwrap();

    assert!(
        matches!(integrated, Integration::Merged(_)),
        "{integrated:?}"
    );
    let task_type = "task".parse().unwrap();
    let stored = store
        .snapshot(TASKS)
        .unwrap()
        .log(&task_type, task)
        .unwrap();
    let merged = Log::new(&task_type, stored.unwrap().records).unwrap();
    let projection = project(&merged);
    let [open] = projection.open_conflicts.as_slice() else {
        panic!("{:?}", projection.open_conflicts);
    };
    assert!(matches!(
        open.conflict.kind,
        ConflictKind::Concurrent { .. }
    ));
    assert_eq!(
        open.conflict.targets[0].part,
        "field:status".parse::<Part>().unwrap()
    );
    assert_eq!(open.conflict.parents.len(), 2);
}
