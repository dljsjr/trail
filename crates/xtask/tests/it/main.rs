#![cfg(unix)]

use std::{fs, os::unix::fs::PermissionsExt, process::Command};

#[test]
fn ci_reports_a_failed_check_and_keeps_going() {
    let dir = tempfile::tempdir().unwrap();
    let cargo = dir.path().join("stub-cargo");
    fs::write(
        &cargo,
        "#!/bin/sh\nprintf '%s\\n' \"$*\"\ncase \"$1\" in nextest) exit 1 ;; esac\n",
    )
    .unwrap();
    fs::set_permissions(&cargo, fs::Permissions::from_mode(0o700)).unwrap();

    let result = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("ci")
        .env_clear()
        .env("PATH", dir.path())
        .env("CARGO", &cargo)
        .output()
        .unwrap();

    assert!(!result.status.success());
    assert_eq!(
        result.stderr,
        b"Error: Checks failed: `cargo nextest run --workspace`\n"
    );
    assert!(result.stdout.ends_with(b"deny --offline check\n"));
}
