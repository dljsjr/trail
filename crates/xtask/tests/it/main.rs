#![cfg(unix)]

use std::{
    fs::{self, Permissions},
    io,
    os::unix::fs::PermissionsExt,
    process::{Command, Output},
};

fn run(task: &str, stub: Option<&str>) -> io::Result<Output> {
    let dir = tempfile::tempdir()?;
    let cargo = dir.path().join("stub-cargo");
    if let Some(stub) = stub {
        fs::write(
            &cargo,
            format!("#!/bin/sh\nprintf '%s\\n' \"$*\"\n{stub}\n"),
        )?;
        fs::set_permissions(&cargo, Permissions::from_mode(0o700))?;
    }

    Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg(task)
        .env_clear()
        .env("PATH", dir.path())
        .env("CARGO", &cargo)
        .output()
}

#[test]
fn ci_runs_every_check_and_reports_all_failures() {
    let result = run("ci", Some(r#"case "$1" in nextest|fmt) exit 1 ;; esac"#)).unwrap();

    assert_eq!(
        String::from_utf8(result.stdout).unwrap(),
        concat!(
            "nextest run --workspace\n",
            "clippy --workspace --all-targets -- -D warnings\n",
            "fmt --check\n",
            "deny --offline check\n",
        )
    );
    assert!(!result.status.success());
    assert_eq!(
        String::from_utf8(result.stderr).unwrap(),
        "Error: Checks failed: `cargo nextest run --workspace`, `cargo fmt --check`\n"
    );
}

#[test]
fn ci_succeeds_when_all_checks_pass() {
    let result = run("ci", Some("")).unwrap();

    assert!(result.status.success());
    assert!(result.stderr.is_empty());
}

#[test]
fn an_unknown_task_does_not_run_the_checks() {
    let result = run("not-a-task", Some("")).unwrap();

    assert!(!result.status.success());
    assert!(result.stdout.is_empty());
    assert_eq!(result.stderr, b"Usage: cargo xtask ci\n");
}

#[test]
fn ci_counts_checks_that_could_not_start_as_failures() {
    let result = run("ci", None).unwrap();

    assert!(!result.status.success());
    let errors = String::from_utf8(result.stderr).unwrap();
    for check in [
        "`cargo nextest run --workspace`",
        "`cargo clippy --workspace --all-targets -- -D warnings`",
        "`cargo fmt --check`",
        "`cargo deny --offline check`",
    ] {
        assert!(errors.contains(check), "did not report {check}: {errors}");
    }
}
