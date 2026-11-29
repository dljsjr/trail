use std::{
    io::{BufRead, BufReader},
    process::Stdio,
    sync::mpsc,
    thread,
    time::Duration,
};

use crate::Trail;

#[test]
fn an_unknown_flag_is_a_usage_error() {
    let trail = Trail::initialized();

    let run = trail.run(&["project", "list", "--bogus"]);

    assert_eq!(run.code, 2);
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr
            .starts_with("Error: unexpected argument '--bogus' found\n"),
        "{}",
        run.stderr
    );
}

#[test]
fn a_malformed_value_is_a_usage_error_that_names_the_value() {
    let trail = Trail::initialized();

    let run = trail.run(&["project", "show", "app"]);

    assert_eq!(run.code, 2);
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr.starts_with("Error: invalid value 'app'"),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr
            .contains("Use 2 to 16 uppercase letters or digits"),
        "{}",
        run.stderr
    );
}

#[test]
fn an_unknown_output_format_is_a_usage_error() {
    let trail = Trail::initialized();

    let run = trail.run(&["-f", "toon", "project", "list"]);

    assert_eq!(run.code, 2);
    assert!(
        run.stderr.contains("Use one of: text, json"),
        "{}",
        run.stderr
    );
}

#[test]
fn a_project_field_with_a_line_break_is_a_usage_error_that_names_its_flag() {
    let trail = Trail::initialized();

    for args in [
        &["project", "create", "APP", "--name", "two\nlines"][..],
        &[
            "project",
            "create",
            "APP",
            "--name",
            "App",
            "--description",
            "two\nlines",
        ],
        &[
            "project",
            "create",
            "APP",
            "--name",
            "App",
            "--when-to-read",
            "two\nlines",
        ],
    ] {
        let flag = args[args.len() - 2];
        let run = trail.run(args);

        assert_eq!(run.code, 2);
        assert_eq!(run.stdout, "");
        assert!(
            run.stderr.starts_with("Error: invalid value "),
            "{}",
            run.stderr
        );
        assert!(run.stderr.contains(flag), "{}", run.stderr);
        assert!(
            run.stderr
                .contains("Use one line of text, without line breaks."),
            "{}",
            run.stderr
        );
    }
}

#[test]
fn a_directory_outside_any_repository_is_an_environment_error() {
    let trail = Trail::default();

    let run = trail.run_in(trail.fixture.root(), &["-C", ".", "project", "list"]);

    assert_eq!(run.code, 1);
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr
            .starts_with("Error: There is no Git repository in "),
        "{}",
        run.stderr
    );
    assert_eq!(run.stderr.lines().count(), 1, "{}", run.stderr);
}

#[test]
fn a_repository_without_a_store_names_the_cause_on_its_own_line() {
    let trail = Trail::default();

    let run = trail.run(&["project", "list"]);

    assert_eq!(run.code, 1);
    assert_eq!(run.stdout, "");
    let lines: Vec<_> = run.stderr.lines().collect();
    assert_eq!(
        lines[0], "Error: cannot open the Trail store",
        "{}",
        run.stderr
    );
    assert!(lines[1].starts_with("Cause: "), "{}", run.stderr);
}

#[test]
fn a_missing_project_is_an_error_with_nothing_on_stdout() {
    let trail = Trail::initialized();

    let run = trail.run(&["-f", "json", "project", "show", "NOPE"]);

    assert_eq!(run.code, 1);
    assert_eq!(run.stdout, "");
    assert_eq!(run.stderr, "Error: project NOPE was not found\n");
}

#[test]
fn a_missing_task_is_an_error_that_names_the_reference() {
    let trail = Trail::initialized();

    let run = trail.run(&["task", "show", "APP-zzzz"]);

    assert_eq!(run.code, 1);
    assert_eq!(run.stdout, "");
    assert_eq!(
        run.stderr,
        "Error: cannot find the requested task\nCause: No task matches \"APP-zzzz\".\n"
    );
}

#[test]
fn help_and_version_go_to_stdout_and_succeed() {
    let trail = Trail::default();

    for flag in ["--help", "--version"] {
        let run = trail.run_in(trail.fixture.root(), &[flag]);

        assert_eq!(run.code, 0);
        assert_eq!(run.stderr, "");
        assert!(run.stdout.contains("trail"), "{}", run.stdout);
    }
}

#[test]
fn a_prune_expire_warning_goes_to_stderr_and_the_command_goes_on() {
    let trail = Trail::initialized();
    trail
        .fixture
        .git(&trail.dir, &["config", "gc.pruneExpire", "now"]);

    let run = trail.run(&["project", "list"]);

    assert_eq!(run.code, 0);
    assert_eq!(run.stdout, "No projects found.\n");
    assert!(
        run.stderr
            .starts_with("Warning: The Git setting gc.pruneExpire is \"now\"."),
        "{}",
        run.stderr
    );
}

#[test]
fn waiting_for_the_lock_is_announced_on_stderr() {
    let trail = Trail::initialized();
    let holder = std::fs::File::options()
        .read(true)
        .write(true)
        .open(trail.dir.join(".git/trail/lock"))
        .unwrap();
    holder.lock().unwrap();

    let mut child = trail
        .fixture
        .command(env!("CARGO_BIN_EXE_trail"), &trail.dir)
        .args(["project", "create", "APP", "--name", "App"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stderr = child.stderr.take().unwrap();
    let (send, receive) = mpsc::channel();
    let reader = thread::spawn(move || {
        let mut notice = String::new();
        BufReader::new(stderr).read_line(&mut notice).unwrap();
        send.send(notice).unwrap();
    });
    let notice = receive.recv_timeout(Duration::from_secs(10));
    holder.unlock().unwrap();
    let output = child.wait_with_output().unwrap();
    reader.join().unwrap();

    let notice = notice.expect("no message during the lock wait");
    assert!(
        notice.starts_with("Another Trail command is running in this repository."),
        "{notice}"
    );
    assert!(output.status.success());
    assert!(output.stdout.starts_with(b"APP: App\n"));
}
