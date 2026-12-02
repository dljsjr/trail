use std::{
    cell::{Cell, RefCell},
    fmt::Display,
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::Duration,
};

use trail_backend::Backend;
use trail_backend_gix::Git;
use trail_config::MinKeyLength;
use trail_layout::StoreRef;
use trail_op::{EntityType, OpKind};
use trail_store::{Error, NewOperation, Receipt, Store};
use trail_testkit::Fixture;

use crate::{
    META, Observer, open_git,
    transaction::{create, operation},
};

/// Fails a test that hangs, as a write that never stops waiting would.
fn within(limit: Duration, test: impl FnOnce() + Send + 'static) {
    let (done, finished) = mpsc::channel();
    let test = thread::spawn(move || {
        test();
        done.send(()).unwrap();
    });
    if let Err(mpsc::RecvTimeoutError::Timeout) = finished.recv_timeout(limit) {
        panic!("the test was still running after {limit:?}");
    }
    if let Err(panic) = test.join() {
        std::panic::resume_unwind(panic);
    }
}

#[test]
fn a_write_beside_git_gc_prune_now_waits_for_it_and_survives() {
    survives_git_gc_prune_now("full");
}

#[test]
fn a_write_without_durability_survives_git_gc_prune_now_too() {
    survives_git_gc_prune_now("off");
}

fn survives_git_gc_prune_now(durability: &'static str) {
    within(Duration::from_secs(60), move || {
        let fixture = Fixture::new();
        let repo = fixture.git_repo("repo");
        fixture.git(&repo, &["config", "trail.durability", durability]);
        let store = Store::init(
            open_git(&repo),
            MinKeyLength::default(),
            &META,
            |_| {},
            &mut (),
        )
        .unwrap();
        let gc = fixture.frozen_gc(&repo);
        let notices = RefCell::new(Vec::new());

        let locked = store
            .lock(|notice: &dyn Display| {
                notices.borrow_mut().push(notice.to_string());
                gc.release();
            })
            .unwrap();
        let mut txn = locked.txn(EntityType::Task).unwrap();
        let task = txn.append(None, vec![create()]).unwrap()[0].entity();
        let commit = txn.commit(&META, &mut ()).unwrap().new;

        assert_eq!(
            *notices.borrow(),
            [format!(
                "Waiting for `git gc` to finish (process {} on {})",
                gc.pid(),
                host(&fixture)
            )]
        );
        drop(locked);
        gc.finish();
        fixture.git(&repo, &["fsck", "--connectivity-only", "--no-progress"]);
        let reopened = Store::open(open_git(&repo)).unwrap();
        let snapshot = reopened.snapshot(EntityType::Task).unwrap();
        assert_eq!(snapshot.tip(), Some(commit));
        let log = snapshot.log(&"task".parse().unwrap(), task).unwrap();
        assert_eq!(log.unwrap().records.len(), 1);
    });
}

/// Appends a task while `gc.pid` names a running process, this one, and runs
/// `meanwhile` once the write waits for it. Then the gc is gone.
fn write_beside_a_gc<B: Backend>(
    store: &Store<B>,
    fixture: &Fixture,
    repo: &Path,
    observer: &mut Observer<B::Id>,
    meanwhile: impl Fn(),
) -> Result<Receipt<B::Id>, Error> {
    let gc_pid = repo.join(".git/gc.pid");
    fs::write(&gc_pid, format!("{} {}", std::process::id(), host(fixture))).unwrap();
    let locked = store.lock(|_: &dyn Display| {
        meanwhile();
        fs::remove_file(&gc_pid).unwrap();
    })?;
    let mut txn = locked.txn(EntityType::Task)?;
    txn.append(None, vec![create()])?;
    txn.commit(&META, observer)
}

fn host(fixture: &Fixture) -> String {
    let host = fixture
        .command("uname", fixture.root())
        .arg("-n")
        .output()
        .unwrap();
    String::from_utf8(host.stdout).unwrap().trim().to_owned()
}

fn rev_parse(fixture: &Fixture, repo: &Path, revision: &str) -> String {
    let output = fixture.git(repo, &["rev-parse", revision]);
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn initialized(fixture: &Fixture) -> (PathBuf, Store<Git>) {
    let repo = fixture.git_repo("repo");
    let store = Store::init(
        open_git(&repo),
        MinKeyLength::default(),
        &META,
        |_| {},
        &mut (),
    )
    .unwrap();
    (repo, store)
}

const TASKS: &str = "refs/trail/tasks";

#[test]
fn a_write_that_the_ref_no_longer_holds_is_reported_as_lost() {
    let fixture = Fixture::new();
    let (repo, store) = initialized(&fixture);
    let mut observed = Observer(Vec::new());
    write_beside_a_gc(&store, &fixture, &repo, &mut observed, || {}).unwrap();
    let before = rev_parse(&fixture, &repo, TASKS);
    observed.0.clear();

    let error = write_beside_a_gc(&store, &fixture, &repo, &mut observed, || {
        fixture.git(&repo, &["update-ref", TASKS, &before]);
    })
    .unwrap_err();

    assert_eq!(
        error.to_string(),
        "Your change was lost because something else moved Git ref `refs/trail/tasks` while Trail was saving it"
    );
    assert!(observed.0.is_empty());
}

#[test]
fn a_write_that_something_else_built_on_is_not_lost() {
    let fixture = Fixture::new();
    let (repo, store) = initialized(&fixture);
    let mut observed = Observer(Vec::new());
    let other = rev_parse(&fixture, &repo, "HEAD");

    // A merge that reaches the write through its second parent only.
    let receipt = write_beside_a_gc(&store, &fixture, &repo, &mut observed, || {
        let new = rev_parse(&fixture, &repo, TASKS);
        let tree = rev_parse(&fixture, &repo, &format!("{TASKS}^{{tree}}"));
        let args = ["commit-tree", "-m", "m", "-p", &other, "-p", &new, &tree];
        let merge = String::from_utf8(fixture.git(&repo, &args).stdout).unwrap();
        fixture.git(&repo, &["update-ref", TASKS, merge.trim()]);
    })
    .unwrap();

    assert_eq!(observed.0.len(), 1);
    assert_ne!(store.tip(receipt.name).unwrap(), Some(receipt.new));
}

#[test]
fn a_write_stops_waiting_when_the_gc_process_dies() {
    within(Duration::from_secs(60), || {
        let fixture = Fixture::new();
        let (repo, store) = initialized(&fixture);
        let sleeper = fixture.command("sleep", &repo).arg("30").spawn().unwrap();
        fs::write(
            repo.join(".git/gc.pid"),
            format!("{} {}", sleeper.id(), host(&fixture)),
        )
        .unwrap();
        let sleeper = RefCell::new(sleeper);

        let locked = store
            .lock(|_: &dyn Display| {
                let mut sleeper = sleeper.borrow_mut();
                sleeper.kill().unwrap();
                sleeper.wait().unwrap();
            })
            .unwrap();
        let mut txn = locked.txn(EntityType::Task).unwrap();
        txn.append(None, vec![create()]).unwrap();
        txn.commit(&META, &mut ()).unwrap();
    });
}

#[test]
fn each_ref_that_moves_under_one_lock_is_confirmed() {
    let fixture = Fixture::new();
    let (repo, store) = initialized(&fixture);
    let gc_pid = repo.join(".git/gc.pid");
    let gc = format!("{} {}", std::process::id(), host(&fixture));
    let moving = Cell::new(EntityType::Identity);

    let locked = store
        .lock(|_: &dyn Display| {
            // As prune would, delete the commit that the ref now names.
            let name = StoreRef::Entity(moving.get());
            let id = rev_parse(&fixture, &repo, name.as_str());
            fs::remove_file(repo.join(".git/objects").join(&id[..2]).join(&id[2..])).unwrap();
            fs::remove_file(&gc_pid).unwrap();
        })
        .unwrap();
    for operation in [identity(), create()] {
        moving.set(operation.entity_type);
        fs::write(&gc_pid, &gc).unwrap();
        let mut txn = locked.txn(operation.entity_type).unwrap();
        txn.append(None, vec![operation]).unwrap();
        txn.commit(&META, &mut ()).unwrap();
    }

    fixture.git(&repo, &["fsck", "--connectivity-only", "--no-progress"]);
}

fn identity() -> NewOperation {
    NewOperation {
        entity_type: EntityType::Identity,
        author: None,
        ..operation(OpKind::Create, br#"{"fields":{"name":"Someone"}}"#)
    }
}

#[test]
fn setting_up_waits_for_a_gc_as_every_other_ref_movement_does() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    let gc_pid = repo.join(".git/gc.pid");
    fs::write(
        &gc_pid,
        format!("{} {}", std::process::id(), host(&fixture)),
    )
    .unwrap();
    let waited = Cell::new(false);

    Store::init(
        open_git(&repo),
        MinKeyLength::default(),
        &META,
        |_: &dyn Display| {
            waited.set(true);
            fs::remove_file(&gc_pid).unwrap();
        },
        &mut (),
    )
    .unwrap();

    assert!(waited.get());
}
