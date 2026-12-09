use std::{
    io::{BufRead, BufReader, Read},
    process::{Child, ExitStatus, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use crate::{Trail, sync::bare_remote};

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

fn joined_writer() -> Trail {
    let seed = Trail::initialized();
    let upstream = bare_remote(&seed, "origin");
    seed.ok(&["project", "create", "APP", "--name", "App"]);
    seed.ok(&["sync", "--push"]);
    let writer = Trail::default();
    writer.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    writer.ok(&["sync"]);
    writer
}

#[test]
fn a_failed_gc_confirmation_keeps_the_published_first_writer_identity() {
    let writer = joined_writer();
    let before = writer.git(&["rev-parse", "refs/trail/data"]);
    std::fs::create_dir(writer.dir.join(".git/gc.pid")).unwrap();

    let run = writer.run(&["task", "create", "-p", "APP", "-t", "First in this clone"]);

    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(run.stdout.is_empty());
    assert!(
        run.stderr
            .starts_with("Error: Couldn't read the `git gc` process file:")
    );
    assert_eq!(writer.git(&["rev-parse", "refs/trail/data^"]), before);
    let tasks = writer.json(&["task", "list"]);
    let [task] = tasks.as_array().unwrap().as_slice() else {
        panic!("expected the one published task: {tasks}");
    };
    assert_eq!(task["title"], "First in this clone");
    let author = task["reporter"]["id"].as_str().unwrap().parse().unwrap();
    let store = trail_store::Store::open(writer.backend()).unwrap();
    let snapshot = store.snapshot().unwrap();
    assert!(snapshot.contains(trail_op::EntityType::Identity, author));
    assert_eq!(
        snapshot.logs(trail_op::EntityType::Identity).unwrap().len(),
        2
    );
    let saved = writer
        .fixture
        .command("git", &writer.dir)
        .args(["config", "--local", "--get", "trail.identity"])
        .output()
        .unwrap();
    assert!(
        saved.status.success(),
        "the published author was not saved as the clone's identity"
    );
    assert_eq!(
        String::from_utf8(saved.stdout).unwrap().trim(),
        author.to_string()
    );

    std::fs::remove_dir(writer.dir.join(".git/gc.pid")).unwrap();
    writer.ok(&[
        "task",
        "update",
        task["key"].as_str().unwrap(),
        "--title",
        "Next write",
    ]);

    assert_eq!(
        store
            .snapshot()
            .unwrap()
            .logs(trail_op::EntityType::Identity)
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn a_failed_gc_confirmation_and_identity_save_report_both_failures() {
    let writer = joined_writer();
    std::fs::create_dir(writer.dir.join(".git/gc.pid")).unwrap();
    std::fs::write(writer.dir.join(".git/config.lock"), b"another Git writer").unwrap();

    let run = writer.run(&[
        "task",
        "create",
        "-p",
        "APP",
        "-t",
        "Published but not confirmed",
    ]);

    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(run.stdout.is_empty());
    let git = writer.dir.join(".git");
    assert_eq!(
        run.stderr,
        format!(
            concat!(
                "Warning: Couldn't save the Git setting `trail.identity`.\n",
                "Caused by:\n",
                "1: Couldn't write the Git config file: {config}\n",
                "2: The lock for resource \"{config}\" could not be obtained immediately after 1 attempt(s). The lockfile at \"{lock}\" might need manual deletion.\n",
                "3: File exists (os error 17) at path \"{lock}\"\n",
                "4: File exists (os error 17) at path \"{lock}\"\n",
                "Error: Couldn't read the `git gc` process file: {gc}\n",
                "Caused by: Is a directory (os error 21)\n"
            ),
            config = git.join("config").display(),
            lock = git.join("config.lock").display(),
            gc = git.join("gc.pid").display(),
        ),
    );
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
