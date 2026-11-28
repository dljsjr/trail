// SPDX-License-Identifier: AGPL-3.0-only

use std::path::Path;

use trail_discover::discover;
use trail_git_config::{Durability, Settings, read};
use trail_repo_check::{Checked, check};
use trail_testkit::Fixture;

fn checked(cwd: &Path) -> Checked {
    check(discover(cwd).unwrap()).unwrap()
}

#[test]
fn reads_per_clone_settings() {
    const CHILD: &str = "TRAIL_TEST_READ_CLONE_SETTINGS";
    if std::env::var_os(CHILD).is_some() {
        assert_eq!(
            read(&checked(Path::new("."))).unwrap(),
            Settings {
                identity: Some("id-for-this-clone".into()),
                remote: Some("upstream".into()),
                durability: Durability::Ordered,
            }
        );
        return;
    }

    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    fixture.git(
        &repo,
        &["config", "--local", "trail.identity", "id-for-this-clone"],
    );
    fixture.git(&repo, &["config", "--local", "trail.remote", "upstream"]);
    fixture.git(&repo, &["config", "--local", "trail.durability", "ordered"]);
    let result = fixture
        .command(std::env::current_exe().unwrap(), &repo)
        .env(CHILD, "1")
        .args(["--exact", "reads_per_clone_settings"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
}

#[test]
fn reads_git_scopes_in_precedence_order() {
    const EXPECTED_REMOTE: &str = "TRAIL_TEST_EXPECTED_REMOTE";
    if let Ok(expected) = std::env::var(EXPECTED_REMOTE) {
        assert_eq!(
            read(&checked(Path::new("."))).unwrap().remote.as_deref(),
            Some(expected.as_str())
        );
        return;
    }

    let fixture = Fixture::new();
    let repo = fixture.git_repo("main");
    let worktree = fixture.git_worktree(&repo, "linked");
    let system = fixture.root().join("system-config");
    std::fs::write(&system, "[trail]\n\tremote = system-scope\n").unwrap();
    let run = |expected: &str| {
        let mut child = fixture.command(std::env::current_exe().unwrap(), &worktree);
        child
            .env_remove("GIT_CONFIG_NOSYSTEM")
            .env("GIT_CONFIG_SYSTEM", &system)
            .env(EXPECTED_REMOTE, expected)
            .args(["--exact", "reads_git_scopes_in_precedence_order"]);
        if expected == "env-scope" {
            child
                .env("GIT_CONFIG_COUNT", "1")
                .env("GIT_CONFIG_KEY_0", "trail.remote")
                .env("GIT_CONFIG_VALUE_0", expected);
        }
        let result = child.output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stdout)
        );
    };

    run("system-scope");
    fixture.git(
        &repo,
        &["config", "--global", "trail.remote", "global-scope"],
    );
    run("global-scope");
    fixture.git(&repo, &["config", "--local", "trail.remote", "local-scope"]);
    run("local-scope");
    fixture.git(&repo, &["config", "extensions.worktreeConfig", "true"]);
    fixture.git(
        &worktree,
        &["config", "--worktree", "trail.remote", "worktree-scope"],
    );
    run("worktree-scope");
    run("env-scope");
}
