use std::{
    fs::{self, File},
    io,
    path::Path,
    process::{Output, Stdio},
    thread,
    time::Duration,
};

use crate::Trail;

/// A pipe that nothing reads, so that every write to it fails.
fn closed_pipe() -> Stdio {
    let (reader, writer) = io::pipe().unwrap();
    drop(reader);
    writer.into()
}

fn run_without_stderr(trail: &Trail, directory: &Path, args: &[&str]) -> Output {
    trail
        .fixture
        .command(env!("CARGO_BIN_EXE_trail"), directory)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(closed_pipe())
        .output()
        .unwrap()
}

#[test]
fn a_failure_that_stderr_cannot_take_keeps_its_exit_status() {
    let trail = Trail::default();

    let output = run_without_stderr(&trail, trail.fixture.root(), &["project", "list"]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
}

#[test]
fn a_warning_that_stderr_cannot_take_leaves_the_command_to_succeed() {
    let trail = Trail::initialized();
    trail
        .fixture
        .git(&trail.dir, &["config", "gc.pruneExpire", "now"]);

    let output = run_without_stderr(&trail, &trail.dir, &["project", "list"]);

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"No projects found.\n");
}

#[test]
fn a_lock_wait_notice_that_stderr_cannot_take_leaves_the_command_waiting() {
    let trail = Trail::initialized();
    let holder = File::options()
        .read(true)
        .write(true)
        .open(trail.dir.join(".git/trail/lock"))
        .unwrap();
    holder.lock().unwrap();

    let mut child = trail
        .fixture
        .command(env!("CARGO_BIN_EXE_trail"), &trail.dir)
        .args(["project", "create", "APP", "--name", "App"])
        .stdout(Stdio::null())
        .stderr(closed_pipe())
        .spawn()
        .unwrap();
    // The notice is due after one second of waiting, and nothing can report it.
    thread::sleep(Duration::from_secs(2));
    holder.unlock().unwrap();

    assert_eq!(child.wait().unwrap().code(), Some(0));
}

#[test]
fn a_rejected_edit_that_stderr_cannot_take_is_still_saved_and_fails_the_command() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let task = trail.json(&["task", "create", "-p", "APP", "-t", "First"]);
    let key = task["key"].as_str().unwrap();
    let path = trail.dir.join(format!(".trail/tasks/APP/{key}.md"));
    let written = fs::read_to_string(&path).unwrap();
    fs::write(&path, "not a task file\n").unwrap();

    let output = run_without_stderr(&trail, &trail.dir, &["task", "list"]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
    assert_eq!(fs::read_to_string(&path).unwrap(), written);
    let saved = fs::read_dir(trail.dir.join(".trail/tasks/.rejected")).unwrap();
    assert_eq!(saved.count(), 1);
}

#[test]
fn a_reader_that_closed_both_pipes_ends_the_command_with_the_sigpipe_status() {
    let trail = Trail::initialized();

    let status = trail
        .fixture
        .command(env!("CARGO_BIN_EXE_trail"), &trail.dir)
        .args(["project", "list"])
        .stdout(closed_pipe())
        .stderr(closed_pipe())
        .status()
        .unwrap();

    assert_eq!(status.code(), Some(141));
}
