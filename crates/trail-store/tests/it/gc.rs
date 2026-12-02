use std::{cell::RefCell, fmt::Display, sync::mpsc, thread, time::Duration};

use trail_config::MinKeyLength;
use trail_op::EntityType;
use trail_store::Store;
use trail_testkit::Fixture;

use crate::{META, open_git, transaction::create};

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
    within(Duration::from_secs(60), || {
        let fixture = Fixture::new();
        let repo = fixture.git_repo("repo");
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

        let host = fixture.command("uname", &repo).arg("-n").output().unwrap();
        let host = String::from_utf8(host.stdout).unwrap();
        assert_eq!(
            *notices.borrow(),
            [format!(
                "Waiting for `git gc` to finish (process {} on {})",
                gc.pid(),
                host.trim()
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
