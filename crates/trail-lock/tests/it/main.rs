use std::{
    error::Error as _,
    fs::{self, File},
    io,
    process::{self, Command},
    thread,
    time::{Duration, Instant},
};

use trail_lock::{Error, Lock};

#[test]
fn a_guard_holds_flock_until_it_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lock");
    let lock = Lock::new(Duration::from_secs(1), Duration::from_secs(10));
    let guard = lock.acquire(&path, |_| unreachable!()).unwrap();
    let peer = File::options().read(true).write(true).open(&path).unwrap();

    assert!(matches!(
        peer.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    drop(guard);
    peer.try_lock().unwrap();
}

#[test]
fn a_holder_replaces_old_diagnostic_contents_with_its_pid_and_host() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lock");
    fs::write(&path, "old metadata".repeat(80)).unwrap();
    let host = Command::new("hostname").output().unwrap();
    assert!(host.status.success());
    let host = String::from_utf8(host.stdout).unwrap();
    let lock = Lock::new(Duration::from_secs(1), Duration::from_secs(10));

    let _guard = lock.acquire(&path, |_| unreachable!()).unwrap();

    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("{} {}\n", process::id(), host.trim_end()),
    );
}

#[test]
fn an_io_failure_reports_lock_context_and_retains_its_cause() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing-parent/lock");

    let error = Lock::default()
        .acquire(&path, |_| unreachable!())
        .unwrap_err();

    assert_eq!(
        error.to_string(),
        format!("Cannot lock the file: {}", path.display())
    );
    let cause = error.source().unwrap().downcast_ref::<io::Error>().unwrap();
    assert_eq!(cause.kind(), io::ErrorKind::NotFound);
}

#[test]
fn acquisition_times_out_when_the_holder_does_not_release_the_lock() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lock");
    let timeout = Duration::from_millis(40);
    let lock = Lock::new(Duration::from_secs(1), timeout);
    let _holder = lock.acquire(&path, |_| unreachable!()).unwrap();

    let start = Instant::now();
    let error = lock.acquire(&path, |_| unreachable!()).unwrap_err();

    assert!(
        matches!(error, Error::Busy { path: ref locked, timeout: waited } if *locked == path && waited == timeout),
        "{error}"
    );
    assert!(start.elapsed() >= timeout);
    assert_eq!(
        error.to_string(),
        format!(
            "Another Trail command did not finish in 0 seconds. Lock file: {}",
            path.display()
        )
    );
}

#[test]
fn a_waiter_reports_the_holder_once_after_the_warning_interval() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lock");
    let warning_after = Duration::from_millis(10);
    let lock = Lock::new(warning_after, Duration::from_millis(250));
    let _holder = lock.acquire(&path, |_| unreachable!()).unwrap();
    let holder = fs::read_to_string(&path).unwrap();
    let start = Instant::now();
    let mut events = Vec::new();

    let _ = lock.acquire(&path, |event| {
        events.push((start.elapsed(), event.to_string()))
    });

    let [(elapsed, message)] = events.as_slice() else {
        panic!("expected one waiting event, got {events:?}");
    };
    assert!(*elapsed >= warning_after);
    let (process, host) = holder.trim_end().split_once(' ').unwrap();
    assert_eq!(
        message,
        &format!(
            "Waiting for another Trail command (process {process} on {host}). Lock file: {}",
            path.display()
        )
    );
}

#[test]
fn a_waiter_names_only_the_lock_file_when_the_holder_left_no_record() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lock");
    let holder = File::create(&path).unwrap();
    holder.lock().unwrap();
    let lock = Lock::new(Duration::ZERO, Duration::from_millis(50));
    let mut message = String::new();

    let _ = lock.acquire(&path, |event| message = event.to_string());

    assert_eq!(
        message,
        format!(
            "Waiting for another Trail command. Lock file: {}",
            path.display()
        )
    );
}

#[test]
fn a_waiter_acquires_the_lock_once_the_holder_releases_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lock");
    let lock = Lock::new(Duration::from_millis(10), Duration::from_millis(250));
    let holder = lock.acquire(&path, |_| unreachable!()).unwrap();

    let waiter = lock.acquire(&path, |_| drop(holder)).unwrap();

    let peer = File::options().read(true).write(true).open(&path).unwrap();
    assert!(matches!(
        peer.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    drop(waiter);
    peer.try_lock().unwrap();
}

#[test]
fn a_waiter_does_not_acquire_a_lock_released_after_its_deadline() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lock");
    let timeout = Duration::from_millis(100);
    let lock = Lock::new(Duration::ZERO, timeout);
    let holder = lock.acquire(&path, |_| unreachable!()).unwrap();

    let error = lock
        .acquire(&path, |_| {
            thread::sleep(timeout);
            drop(holder);
        })
        .unwrap_err();

    assert!(matches!(error, Error::Busy { .. }), "{error}");
}
