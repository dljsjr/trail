// SPDX-License-Identifier: AGPL-3.0-only

// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(clippy::unwrap_used)]

mod remote;

use std::path::Path;
use std::process::Command;

use trail_fsync::Durability;
use trail_git_config::{GitConfig, PruneExpireWarning, Settings, identity, set_identity};
use trail_repository::{Checked, open};
use trail_testkit::Fixture;

const ID: &str = "abcd000000000000000000000000000000000000000000000000";

fn config(cwd: &Path) -> GitConfig {
    GitConfig::open(&checked(cwd)).unwrap()
}

fn checked(cwd: &Path) -> Checked {
    open(cwd).unwrap()
}

fn run_child(fixture: &Fixture, dir: &Path, test: &str, configure: impl FnOnce(&mut Command)) {
    let mut child = fixture.command(std::env::current_exe().unwrap(), dir);
    child.args(["--exact", test]);
    configure(&mut child);
    let result = child.output().unwrap();
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(
        result.status.success() && stdout.contains("1 passed"),
        "{stdout}\n{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn reads_git_user_from_effective_config() {
    const CHILD: &str = "TRAIL_TEST_GIT_USER";
    if std::env::var_os(CHILD).is_some() {
        let user = config(Path::new(".")).user().unwrap();
        assert_eq!(user.name.as_deref(), Some("Local Name"));
        assert_eq!(user.email.as_deref(), Some("global@example.com"));
        return;
    }

    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    fixture.git(
        &repo,
        &["config", "--global", "user.email", "global@example.com"],
    );
    fixture.git(&repo, &["config", "--local", "user.name", "Local Name"]);
    run_child(
        &fixture,
        &repo,
        "reads_git_user_from_effective_config",
        |child| {
            child.env(CHILD, "1");
        },
    );
}

#[test]
fn rejects_noncanonical_trail_identity() {
    const CHILD: &str = "TRAIL_TEST_BAD_IDENTITY";
    if std::env::var_os(CHILD).is_some() {
        let error = identity(&checked(Path::new("."))).unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("Git setting `trail.identity` isn't a valid identity ID")
        );
        assert!(std::error::Error::source(&error).is_some());
        return;
    }

    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    let uppercase = format!("{:0<52}", "AB12");
    for bad in ["ab12", &uppercase, ""] {
        fixture.git(&repo, &["config", "--local", "trail.identity", bad]);
        run_child(
            &fixture,
            &repo,
            "rejects_noncanonical_trail_identity",
            |child| {
                child.env(CHILD, "1");
            },
        );
    }
}

#[test]
fn reads_per_clone_settings() {
    const CHILD: &str = "TRAIL_TEST_READ_CLONE_SETTINGS";
    if std::env::var_os(CHILD).is_some() {
        assert_eq!(
            identity(&checked(Path::new("."))).unwrap(),
            Some(ID.parse().unwrap())
        );
        assert_eq!(
            config(Path::new(".")).settings().unwrap(),
            Settings {
                durability: Durability::On,
                prune_expire_warning: None,
            }
        );
        return;
    }

    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    fixture.git(&repo, &["config", "--local", "trail.identity", ID]);
    run_child(&fixture, &repo, "reads_per_clone_settings", |child| {
        child.env(CHILD, "1");
    });
}

#[test]
fn reads_durability_from_git_and_rejects_invalid_values() {
    const CHILD: &str = "TRAIL_TEST_DURABILITY";
    if let Ok(value) = std::env::var(CHILD) {
        let result = config(Path::new(".")).settings();
        match value.as_str() {
            "on" => assert_eq!(result.unwrap().durability, Durability::On),
            "off" => assert_eq!(result.unwrap().durability, Durability::Off),
            _ => {
                assert!(
                    matches!(result.unwrap_err(), trail_git_config::Error::Durability(trail_fsync::Error::InvalidDurability(received)) if received == value)
                );
            }
        }
        return;
    }

    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    fixture.git(&repo, &["config", "--global", "trail.durability", "off"]);
    let run = |value: &str, environment: &[(&str, &str)]| {
        run_child(
            &fixture,
            &repo,
            "reads_durability_from_git_and_rejects_invalid_values",
            |child| {
                child.env(CHILD, value).envs(environment.iter().copied());
            },
        );
    };
    run("off", &[]);
    fixture.git(&repo, &["config", "--local", "trail.durability", "on"]);
    run("on", &[]);
    run(
        "off",
        &[
            ("GIT_CONFIG_COUNT", "1"),
            ("GIT_CONFIG_KEY_0", "trail.durability"),
            ("GIT_CONFIG_VALUE_0", "off"),
        ],
    );
    for removed in ["full", "ordered"] {
        fixture.git(&repo, &["config", "--local", "trail.durability", removed]);
        run(removed, &[]);
    }
}

#[test]
fn sync_remotes_default_to_origin() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");

    let remotes = config(&repo).sync_remotes().unwrap();

    assert_eq!(remotes.fetch.as_str(), "origin");
    assert!(remotes.also_fetch.is_empty());
    assert_eq!(remotes.push.as_str(), "origin");
}

#[test]
fn every_value_of_trail_fetch_is_read_in_order() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    for remote in ["upstream", "origin"] {
        fixture.git(&repo, &["config", "--add", "trail.fetch", remote]);
    }
    fixture.git(&repo, &["config", "trail.push", "fork"]);

    let remotes = config(&repo).sync_remotes().unwrap();

    assert_eq!(remotes.fetch.as_str(), "upstream");
    let also: Vec<_> = remotes
        .also_fetch
        .iter()
        .map(|name| name.as_str())
        .collect();
    assert_eq!(also, ["origin"]);
    assert_eq!(remotes.push.as_str(), "fork");
}

#[test]
fn reads_git_scopes_in_precedence_order() {
    const EXPECTED_REMOTE: &str = "TRAIL_TEST_EXPECTED_REMOTE";
    if let Ok(expected) = std::env::var(EXPECTED_REMOTE) {
        assert_eq!(
            config(Path::new(".")).sync_remotes().unwrap().push.as_str(),
            expected
        );
        return;
    }

    let fixture = Fixture::new();
    let repo = fixture.git_repo("main");
    let worktree = fixture.git_worktree(&repo, "linked");
    let system = fixture.root().join("system-config");
    std::fs::write(&system, "[trail]\n\tpush = system-scope\n").unwrap();
    let run = |expected: &str| {
        run_child(
            &fixture,
            &worktree,
            "reads_git_scopes_in_precedence_order",
            |child| {
                child
                    .env_remove("GIT_CONFIG_NOSYSTEM")
                    .env("GIT_CONFIG_SYSTEM", &system)
                    .env(EXPECTED_REMOTE, expected);
                if expected == "env-scope" {
                    child
                        .env("GIT_CONFIG_COUNT", "1")
                        .env("GIT_CONFIG_KEY_0", "trail.push")
                        .env("GIT_CONFIG_VALUE_0", expected);
                }
            },
        );
    };

    run("system-scope");
    fixture.git(&repo, &["config", "--global", "trail.push", "global-scope"]);
    run("global-scope");
    fixture.git(&repo, &["config", "--local", "trail.push", "local-scope"]);
    run("local-scope");
    fixture.git(&repo, &["config", "extensions.worktreeConfig", "true"]);
    fixture.git(
        &worktree,
        &["config", "--worktree", "trail.push", "worktree-scope"],
    );
    run("worktree-scope");
    run("env-scope");
}

#[test]
fn writes_identity_only_to_the_local_config_shared_by_worktrees() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("main");
    let worktree = fixture.git_worktree(&repo, "linked");
    fixture.git(
        &repo,
        &["config", "--global", "trail.identity", "global-id"],
    );
    fixture.git(&repo, &["config", "--local", "trail.identity", "local-id"]);
    fixture.git(&repo, &["config", "--local", "trail.remote", "upstream"]);
    fixture.git(&repo, &["config", "extensions.worktreeConfig", "true"]);
    fixture.git(
        &worktree,
        &["config", "--worktree", "trail.identity", "worktree-id"],
    );

    set_identity(&checked(&worktree), ID.parse().unwrap(), Durability::On).unwrap();
    let expected_local = format!("{ID}\n");

    for (scope, key, expected) in [
        ("--local", "trail.identity", expected_local.as_str()),
        ("--local", "trail.remote", "upstream\n"),
        ("--worktree", "trail.identity", "worktree-id\n"),
        ("--global", "trail.identity", "global-id\n"),
    ] {
        assert_eq!(
            fixture
                .git(&worktree, &["config", scope, "--get", key])
                .stdout,
            expected.as_bytes()
        );
    }
}

#[test]
fn writes_new_identity_to_non_colocated_jj_git_config() {
    let fixture = Fixture::new();
    let repo = fixture.jj_repo("internal", false);
    let git_dir = repo.join(".jj/repo/store/git");

    set_identity(&checked(&repo), ID.parse().unwrap(), Durability::On).unwrap();

    let output = fixture.git(
        &repo,
        &[
            "--git-dir",
            git_dir.to_str().unwrap(),
            "config",
            "--local",
            "--get",
            "trail.identity",
        ],
    );
    assert_eq!(output.stdout, format!("{ID}\n").as_bytes());
    assert!(!repo.join(".git").exists());
}

#[test]
fn warns_about_short_and_uninterpretable_prune_expiration() {
    use PruneExpireWarning::{UnderOneHour, Unreadable};

    const CASE: &str = "TRAIL_TEST_PRUNE_CASE";
    let cases = [
        ("now", Some(UnderOneHour("now".into()))),
        ("all", Some(UnderOneHour("all".into()))),
        (
            "59.minutes.ago",
            Some(UnderOneHour("59.minutes.ago".into())),
        ),
        ("1.hour.ago", None),
        ("61.minutes.ago", None),
        ("never", None),
        ("not a date", Some(Unreadable("not a date".into()))),
        ("", Some(Unreadable(String::new()))),
    ];
    if let Ok(index) = std::env::var(CASE) {
        let (value, warning) = &cases[index.parse::<usize>().unwrap()];
        assert_eq!(
            &config(Path::new("."))
                .settings()
                .unwrap()
                .prune_expire_warning,
            warning,
            "{value:?}"
        );
        return;
    }

    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    for (index, (value, _)) in cases.iter().enumerate() {
        fixture.git(&repo, &["config", "--local", "gc.pruneExpire", value]);
        run_child(
            &fixture,
            &repo,
            "warns_about_short_and_uninterpretable_prune_expiration",
            |child| {
                child.env(CASE, index.to_string());
            },
        );
    }
}

#[cfg(unix)]
#[test]
fn identity_write_preserves_private_config_permissions() {
    use std::fs::{Permissions, metadata, set_permissions};
    use std::os::unix::fs::PermissionsExt;

    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    let config = repo.join(".git/config");
    set_permissions(&config, Permissions::from_mode(0o600)).unwrap();

    set_identity(&checked(&repo), ID.parse().unwrap(), Durability::On).unwrap();

    assert_eq!(
        metadata(config).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn each_message_names_the_git_setting_and_the_fix() {
    use trail_git_config::Error;

    let path = std::path::PathBuf::from("/work/repo/.git");
    let cases = [
        (
            PruneExpireWarning::UnderOneHour("now".to_owned()).to_string(),
            "Git setting `gc.pruneExpire` is `now`, which lets `git gc` delete new Trail data.",
        ),
        (
            PruneExpireWarning::Unreadable("soon".to_owned()).to_string(),
            "Git setting `gc.pruneExpire` has a value Trail doesn't understand: `soon`.",
        ),
        (
            Error::Open {
                path: path.clone(),
                source: "bad".into(),
            }
            .to_string(),
            "Couldn't open the Git repository: /work/repo/.git",
        ),
        (
            Error::ConfigEncoding {
                key: "user.name",
                source: String::from_utf8(vec![0xff]).unwrap_err(),
            }
            .to_string(),
            "Git setting `user.name` isn't valid UTF-8",
        ),
        (
            Error::WriteIdentity {
                path,
                source: "bad".into(),
            }
            .to_string(),
            "Couldn't write the Git config file: /work/repo/.git",
        ),
    ];
    for (message, expected) in cases {
        assert_eq!(message, expected);
    }
}

#[test]
fn a_bad_durability_setting_shows_the_setting_as_its_own_message() {
    let error =
        trail_git_config::Error::from(trail_fsync::Error::InvalidDurability("x".to_owned()));

    assert_eq!(
        error.to_string(),
        "Git setting `trail.durability` must be `on` or `off`, not `x`"
    );
}

#[test]
fn a_prune_expire_value_with_a_control_character_is_shown_escaped() {
    assert_eq!(
        PruneExpireWarning::UnderOneHour("a\nb".to_owned()).to_string(),
        "Git setting `gc.pruneExpire` is `a\\nb`, which lets `git gc` delete new Trail data."
    );
    assert_eq!(
        PruneExpireWarning::Unreadable("a\nb".to_owned()).to_string(),
        "Git setting `gc.pruneExpire` has a value Trail doesn't understand: `a\\nb`."
    );
}

#[test]
fn the_configuration_is_read_once_when_it_is_opened() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    fixture.git(&repo, &["config", "trail.fetch", "fork"]);
    fixture.git(&repo, &["config", "remote.fork.url", "../fork"]);
    fixture.git(&repo, &["config", "trail.durability", "off"]);
    fixture.git(&repo, &["config", "user.name", "Before"]);
    let opened = config(&repo);
    fixture.git(&repo, &["config", "trail.fetch", "other"]);
    fixture.git(&repo, &["config", "--unset", "remote.fork.url"]);
    fixture.git(&repo, &["config", "trail.durability", "on"]);
    fixture.git(&repo, &["config", "user.name", "After"]);

    assert_eq!(opened.user().unwrap().name.as_deref(), Some("Before"));
    assert_eq!(opened.settings().unwrap().durability, Durability::Off);
    assert_eq!(opened.sync_remotes().unwrap().fetch.to_string(), "fork");
    opened.remote(&"fork".parse().unwrap()).unwrap();
}
