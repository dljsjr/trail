use std::{
    io::{BufRead, BufReader, Read},
    process::{Child, ExitStatus, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use crate::Trail;

/// Fails a test whose command hangs, as one that never stops waiting would.
fn exit_within(child: &mut Child, limit: Duration) -> ExitStatus {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        if start.elapsed() >= limit {
            child.kill().unwrap();
            panic!("the command was still running after {limit:?}");
        }
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_change_made_beside_git_gc_prune_now_survives_it() {
    let trail = Trail::initialized();
    trail.ok(&[
        "project",
        "create",
        "APP",
        "--name",
        "App",
        "--description",
        "Test project",
        "--when-to-read",
        "Tests",
    ]);
    let task = trail.json(&["task", "create", "-p", "APP", "-t", "First"]);
    let key = task["key"].as_str().unwrap();
    let gc = trail.fixture.frozen_gc(&trail.dir);

    let mut child = trail
        .fixture
        .command(env!("CARGO_BIN_EXE_trail"), &trail.dir)
        .args(["task", "update", key, "--priority", "HIGH"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = BufReader::new(child.stderr.take().unwrap());
    let (send, receive) = mpsc::channel();
    let reader = thread::spawn(move || {
        let mut notice = String::new();
        stderr.read_line(&mut notice).unwrap();
        send.send(notice).unwrap();
        let mut rest = String::new();
        stderr.read_to_string(&mut rest).unwrap();
        rest
    });
    let notice = receive.recv_timeout(Duration::from_secs(30));
    gc.release();
    let status = exit_within(&mut child, Duration::from_secs(30));
    let rest = reader.join().unwrap();

    let notice = notice.expect("no message during the gc wait");
    let expected = format!("Waiting for `git gc` to finish (process {} on ", gc.pid());
    assert!(notice.starts_with(&expected), "{notice}");
    assert!(status.success(), "{rest}");
    assert_eq!(rest, "");
    gc.finish();
    trail.fixture.git(
        &trail.dir,
        &["fsck", "--connectivity-only", "--no-progress"],
    );
    assert_eq!(trail.json(&["task", "show", key])["priority"], "HIGH");
}
