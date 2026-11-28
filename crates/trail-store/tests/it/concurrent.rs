use std::{
    collections::BTreeSet,
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
    process::{Child, Stdio},
    thread,
    time::{Duration, Instant},
};

use trail_config::MinKeyLength;
use trail_op::{EntityType, OpKind, Record};
use trail_store::Store;
use trail_testkit::Fixture;

use crate::{
    META, open_git,
    transaction::{create, operation},
};

const WRITERS: usize = 8;
const WRITES: usize = 3;
const READY: &str = "TRAIL_TEST_WRITER_READY";
const ENTITY: &str = "TRAIL_TEST_WRITER_ENTITY";

#[test]
fn eight_processes_lose_no_acknowledged_write_in_plain_git() {
    if run_writer() {
        return;
    }
    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    run_writers(
        &fixture,
        &repo,
        &repo,
        "concurrent::eight_processes_lose_no_acknowledged_write_in_plain_git",
    );
}

#[test]
fn eight_processes_lose_no_acknowledged_write_across_jj_workspaces() {
    if run_writer() {
        return;
    }
    let fixture = Fixture::new();
    let first = fixture.jj_repo("repo", true);
    let second = fixture.jj_workspace(&first, "second");
    run_writers(
        &fixture,
        &first,
        &second,
        "concurrent::eight_processes_lose_no_acknowledged_write_across_jj_workspaces",
    );
}

fn run_writer() -> bool {
    let Some(ready) = std::env::var_os(READY).map(PathBuf::from) else {
        return false;
    };
    let entity = std::env::var(ENTITY).unwrap().parse().unwrap();
    let store = Store::open(open_git(Path::new("."))).unwrap();
    let mut acknowledged = String::new();
    for _ in 0..WRITES {
        let locked = store.lock(|_| fs::write(&ready, []).unwrap()).unwrap();
        let mut txn = locked.txn(EntityType::Task).unwrap();
        let change = operation(OpKind::SetBody, br#"{"body":"Written by a contender"}"#);
        let id = txn.append(Some(entity), vec![change]).unwrap()[0].id();
        txn.commit(&META, &mut ()).unwrap();
        acknowledged.push_str(&id.to_string());
        acknowledged.push('\n');
    }
    fs::write(ready.with_extension("ack"), acknowledged).unwrap();
    true
}

fn run_writers(fixture: &Fixture, primary: &Path, other: &Path, test: &str) {
    fixture.git(primary, &["config", "--local", "trail.durability", "full"]);
    let store = Store::init(
        open_git(primary),
        MinKeyLength::default(),
        &META,
        |_| {},
        &mut (),
    )
    .unwrap();
    let entity = {
        let locked = store.lock(|_| unreachable!()).unwrap();
        let mut txn = locked.txn(EntityType::Task).unwrap();
        let entity = txn.append(None, vec![create()]).unwrap()[0].entity();
        txn.commit(&META, &mut ()).unwrap();
        entity
    };

    // Hold the real flock until every child has tried to enter the same critical section.
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .open(primary.join(".git/trail/lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let mut children = Vec::new();
    for index in 0..WRITERS {
        let ready = fixture.root().join(format!("writer-{index}.ready"));
        let path = if index % 2 == 0 { primary } else { other };
        let child = fixture
            .command(std::env::current_exe().unwrap(), path)
            .args(["--exact", test])
            .env(READY, &ready)
            .env(ENTITY, entity.to_string())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        children.push((ready, child));
    }
    let blocked = wait_until(|| {
        if children.iter().all(|(ready, _)| ready.exists()) {
            return Some(true);
        }
        children
            .iter_mut()
            .any(|(_, child)| exited(child))
            .then_some(false)
    })
    .unwrap_or(false);
    drop(lock);

    let finished = wait_until(|| {
        children
            .iter_mut()
            .all(|(_, child)| exited(child))
            .then_some(())
    })
    .is_some();
    if !finished {
        for (_, child) in &mut children {
            let _ = child.kill();
            child.wait().unwrap();
        }
        panic!("the writers did not finish within the test deadline");
    }
    let mut acknowledged = BTreeSet::new();
    for (ready, child) in children {
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{} failed with {}:\n{}\n{}",
            ready.display(),
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let ids = fs::read_to_string(ready.with_extension("ack")).unwrap();
        acknowledged.extend(ids.lines().map(str::to_owned));
    }
    assert!(
        blocked,
        "not all writers waited for the common-directory lock"
    );
    assert_eq!(acknowledged.len(), WRITERS * WRITES);

    for path in [primary, other] {
        let store = Store::open(open_git(path)).unwrap();
        let snapshot = store.snapshot(EntityType::Task).unwrap();
        let log = snapshot
            .log(&"task".parse().unwrap(), entity)
            .unwrap()
            .unwrap();
        assert_eq!(log.records.len(), 1 + WRITERS * WRITES);
        assert_eq!(
            log.records[1..]
                .iter()
                .map(|record| record.id().to_string())
                .collect::<BTreeSet<_>>(),
            acknowledged
        );
        assert!(
            log.records
                .iter()
                .map(Record::lamport)
                .eq(1..=log.records.len() as u64)
        );
    }
}

fn exited(child: &mut Child) -> bool {
    child.try_wait().unwrap().is_some()
}

fn wait_until<T>(mut check: impl FnMut() -> Option<T>) -> Option<T> {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(value) = check() {
            return Some(value);
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(10));
    }
}
