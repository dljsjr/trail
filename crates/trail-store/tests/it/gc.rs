use std::{
    cell::{Cell, RefCell},
    fmt::Display,
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::Duration,
};

use trail_op::{EntityType, OpKind};
use trail_store::{Error, NewOperation, NewOrigin, Receipt, Store};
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
    survives_git_gc_prune_now("on");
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
        let store = Store::init(open_git(&repo), &META, |_| {}, &mut ()).unwrap();
        let gc = fixture.frozen_gc(&repo);
        let notices = RefCell::new(Vec::new());

        let mut locked = store
            .lock(|notice: &dyn Display| {
                notices.borrow_mut().push(notice.to_string());
                gc.release();
            })
            .unwrap();
        let mut txn = locked.txn().unwrap();
        let task = txn
            .append(EntityType::Task, None, vec![create()])
            .unwrap()
            .entity();
        let commit = txn.commit(&META).unwrap().confirm(&mut ()).unwrap().new;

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
        let snapshot = reopened.snapshot().unwrap();
        assert_eq!(snapshot.tip(), commit);
        let log = snapshot.log(EntityType::Task, task).unwrap();
        assert_eq!(log.unwrap().records.iter().len(), 1);
    });
}

/// Appends a task while `gc.pid` names a running process, this one, and runs
/// `meanwhile` once the write waits for it. Then the gc is gone.
fn write_beside_a_gc(
    store: &Store,
    fixture: &Fixture,
    repo: &Path,
    observer: &mut Observer,
    meanwhile: impl Fn(),
) -> Result<Receipt, Error> {
    let gc_pid = repo.join(".git/gc.pid");
    fs::write(&gc_pid, format!("{} {}", std::process::id(), host(fixture))).unwrap();
    let mut locked = store.lock(|_: &dyn Display| {
        meanwhile();
        fs::remove_file(&gc_pid).unwrap();
    })?;
    let mut txn = locked.txn()?;
    txn.append(EntityType::Task, None, vec![create()])?;
    txn.commit(&META)?.confirm(observer)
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

fn initialized(fixture: &Fixture) -> (PathBuf, Store) {
    let repo = fixture.git_repo("repo");
    let store = Store::init(open_git(&repo), &META, |_| {}, &mut ()).unwrap();
    (repo, store)
}

const TASKS: &str = "refs/trail/data";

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
        "Your change was lost because something else moved Git ref `refs/trail/data` while Trail was saving it"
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
    assert_ne!(store.tip().unwrap(), receipt.new);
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

        let mut locked = store
            .lock(|_: &dyn Display| {
                let mut sleeper = sleeper.borrow_mut();
                sleeper.kill().unwrap();
                sleeper.wait().unwrap();
            })
            .unwrap();
        let mut txn = locked.txn().unwrap();
        txn.append(EntityType::Task, None, vec![create()]).unwrap();
        txn.commit(&META).unwrap().confirm(&mut ()).unwrap();
    });
}

#[test]
fn each_ref_that_moves_under_one_lock_is_confirmed() {
    let fixture = Fixture::new();
    let (repo, store) = initialized(&fixture);
    let gc_pid = repo.join(".git/gc.pid");
    let gc = format!("{} {}", std::process::id(), host(&fixture));
    let moving = Cell::new(EntityType::Identity);

    let mut locked = store
        .lock(|_: &dyn Display| {
            // As prune would, delete the commit that the ref now names.

            let id = rev_parse(&fixture, &repo, trail_layout::DATA_REF);
            fs::remove_file(repo.join(".git/objects").join(&id[..2]).join(&id[2..])).unwrap();
            fs::remove_file(&gc_pid).unwrap();
        })
        .unwrap();
    for (ty, operation) in [
        (EntityType::Identity, identity()),
        (EntityType::Task, create()),
    ] {
        moving.set(ty);
        fs::write(&gc_pid, &gc).unwrap();
        let mut txn = locked.txn().unwrap();
        txn.append(ty, None, vec![operation]).unwrap();
        txn.commit(&META).unwrap().confirm(&mut ()).unwrap();
    }

    fixture.git(&repo, &["fsck", "--connectivity-only", "--no-progress"]);
}

fn identity() -> NewOperation {
    NewOperation {
        origin: NewOrigin::CreateIdentity,
        ..operation(OpKind::Create, br#"{"fields":{"name":"Someone"}}"#)
    }
}

#[test]
fn publication_can_succeed_before_gc_confirmation_fails() {
    let f = Fixture::new();
    let (repo, store) = initialized(&f);
    let old = store.tip().unwrap();
    fs::create_dir(repo.join(".git/gc.pid")).unwrap();
    let mut lock = store.lock(|_| {}).unwrap();
    let mut txn = lock.txn().unwrap();
    txn.append(EntityType::Task, None, vec![create()]).unwrap();

    let publication = txn.commit(&META).unwrap();
    let published = store.tip().unwrap();
    let mut observer = Observer(Vec::new());
    let error = publication.confirm(&mut observer).unwrap_err();

    assert_ne!(old, published);
    assert_eq!(store.tip().unwrap(), published);
    assert!(matches!(error, Error::Guard(_)), "{error:?}");
    assert!(observer.0.is_empty());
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
