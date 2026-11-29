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
            .starts_with("Error: Unexpected argument '--bogus' found\n"),
        "{}",
        run.stderr
    );
}

#[test]
fn a_malformed_value_is_a_usage_error_that_names_the_argument_and_the_rule() {
    let trail = Trail::initialized();

    let run = trail.run(&["project", "show", "app"]);

    assert_eq!(run.code, 2);
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr.starts_with(
            "Error: The value for <KEY> is not valid. \"app\" is not a valid project key. Use 2 to 16 uppercase letters or digits, and start with a letter.\n"
        ),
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
            run.stderr.starts_with("Error: The value for "),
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
fn a_repository_without_trail_data_says_how_to_set_it_up() {
    let trail = Trail::default();

    let run = trail.run(&["project", "list"]);

    assert_eq!(run.code, 1);
    assert_eq!(run.stdout, "");
    assert_eq!(
        run.stderr,
        "Error: The Git ref refs/trail/config does not exist, so Trail is not set up in this repository. Run `trail init` to set it up.\n"
    );
}

#[test]
fn a_second_init_names_what_failed_and_then_its_cause_on_its_own_line() {
    let trail = Trail::initialized();

    let run = trail.run(&["init"]);

    assert_eq!(run.code, 1);
    assert_eq!(run.stdout, "");
    assert_eq!(
        run.stderr,
        "Error: Trail cannot set up this repository.\nCause: Trail is already set up here: the Git ref refs/trail/config exists.\n"
    );
}

#[test]
fn a_missing_project_is_an_error_with_nothing_on_stdout() {
    let trail = Trail::initialized();

    let run = trail.run(&["-f", "json", "project", "show", "NOPE"]);

    assert_eq!(run.code, 1);
    assert_eq!(run.stdout, "");
    assert_eq!(
        run.stderr,
        "Error: There is no project with the key NOPE. Run `trail project list` to see the projects.\n"
    );
}

#[test]
fn a_missing_task_is_an_error_that_names_the_reference() {
    let trail = Trail::initialized();

    let run = trail.run(&["task", "show", "APP-zzzz"]);

    assert_eq!(run.code, 1);
    assert_eq!(run.stdout, "");
    assert_eq!(
        run.stderr,
        "Error: No task matches \"APP-zzzz\". Run `trail task list` to see the tasks.\n"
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

#[test]
fn a_bad_assignee_names_the_value_and_the_two_forms() {
    let trail = Trail::initialized();

    let run = trail.run(&["task", "update", "APP-abcd", "-a", "someone"]);

    assert_eq!(run.code, 2);
    assert!(
        run.stderr.starts_with(
            "Error: The value for --assignee <ASSIGNEE> is not valid. \"someone\" is not an identity ID. Use the ID of an identity, or none to remove the assignee.\n"
        ),
        "{}",
        run.stderr
    );
}

#[test]
fn every_argument_in_every_help_text_has_a_description() {
    let trail = Trail::default();
    let commands: &[&[&str]] = &[
        &["--help"],
        &["init", "--help"],
        &["project", "--help"],
        &["project", "create", "--help"],
        &["project", "list", "--help"],
        &["project", "show", "--help"],
        &["task", "--help"],
        &["task", "create", "--help"],
        &["task", "show", "--help"],
        &["task", "list", "--help"],
        &["task", "update", "--help"],
        &["task", "pickup", "--help"],
        &["task", "complete", "--help"],
        &["task", "reopen", "--help"],
    ];
    for args in commands {
        let run = trail.run_in(trail.fixture.root(), args);
        let mut in_list = false;
        for line in run.stdout.lines() {
            if line.is_empty() || !line.starts_with(' ') {
                in_list = line.ends_with(':') && line != "Usage:";
                continue;
            }
            if in_list {
                let description = line
                    .trim_start()
                    .split_once("  ")
                    .map(|(_, rest)| rest.trim());
                assert!(
                    description.is_some_and(|text| !text.is_empty()),
                    "{args:?}: no description for {line:?}"
                );
            }
        }
    }
}

#[test]
fn the_command_list_describes_each_command_in_plain_words() {
    let trail = Trail::default();

    let run = trail.run_in(trail.fixture.root(), &["--help"]);

    assert!(
        run.stdout
            .contains("init     Set up Trail in this repository\n"),
        "{}",
        run.stdout
    );
    let run = trail.run_in(trail.fixture.root(), &["task", "--help"]);
    assert!(
        run.stdout
            .contains("pickup    Start a task and assign it to your identity\n"),
        "{}",
        run.stdout
    );
}

#[test]
fn a_bad_identity_setting_names_the_setting_and_then_the_rule_that_it_breaks() {
    let trail = Trail::initialized();
    trail
        .fixture
        .git(&trail.dir, &["config", "trail.identity", "BAD"]);

    let run = trail.run(&["project", "list"]);

    assert_eq!(run.code, 1);
    assert_eq!(
        run.stderr,
        "Error: The Git setting trail.identity is not a valid identity ID. Set it to the ID of a Trail identity.\nCause: The text has 3 characters. It must have 52.\n"
    );
}
