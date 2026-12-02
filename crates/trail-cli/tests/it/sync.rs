use std::{fs, path::Path};

use crate::Trail;

#[test]
fn sync_with_no_store_names_the_requested_remote_without_initializing() {
    let trail = Trail::default();
    bare_remote(&trail, "fork");

    let result = trail.run(&["sync", "fork"]);

    assert_eq!(result.code, 1, "{}", result.stderr);
    assert!(result.stdout.is_empty());
    assert_eq!(
        result.stderr,
        "Error: Neither this repository nor Git remote `fork` has Trail data\nHint: Run `trail init` to set it up.\n"
    );
    assert!(store_refs(&trail, &trail.dir).is_empty());
}

#[test]
fn sync_selects_an_explicit_remote_then_the_git_setting_then_origin() {
    let trail = Trail::default();
    bare_remote(&trail, "fork");
    bare_remote(&trail, "origin");
    trail.git(&["config", "trail.remote", "fork"]);

    let configured = trail.run(&["sync"]);
    let explicit = trail.run(&["sync", "origin"]);
    trail.git(&["config", "--unset", "trail.remote"]);
    let default = trail.run(&["sync"]);

    for (result, name) in [
        (configured, "fork"),
        (explicit, "origin"),
        (default, "origin"),
    ] {
        assert_eq!(result.code, 1);
        assert!(
            result.stderr.contains(&format!("nor Git remote `{name}`")),
            "{}",
            result.stderr
        );
    }
}

#[test]
fn a_foreign_store_refusal_precedes_even_the_hand_edit_import() {
    let local = Trail::initialized();
    let upstream = bare_remote(&local, "fork");
    let foreign = Trail::initialized();
    new_task(&foreign, "From the remote");
    foreign.git(&[
        "push",
        upstream.to_str().unwrap(),
        "refs/trail/*:refs/trail/*",
    ]);
    let task = new_task(&local, "Only here");
    let file = local.dir.join(format!(".trail/tasks/APP/{task}.md"));
    let original = fs::read_to_string(&file).unwrap();
    let edited = original.replace("title: Only here", "title: An unimported edit");
    assert_ne!(original, edited);
    fs::write(&file, &edited).unwrap();
    let before = store_refs(&local, &local.dir);
    let remote_before = store_refs(&local, &upstream);

    let result = local.run(&["sync", "fork"]);

    assert_eq!(result.code, 1, "{}", result.stderr);
    assert!(result.stdout.is_empty());
    assert_eq!(
        result.stderr,
        "Error: Can't sync with Git remote `fork`\nCaused by: The Git remote holds different Trail data\nHint: Check that `fork` is the Git remote you want to sync with.\n"
    );
    assert_eq!(store_refs(&local, &local.dir), before);
    assert_eq!(store_refs(&local, &upstream), remote_before);
    assert_eq!(fs::read_to_string(file).unwrap(), edited);
    assert!(
        local
            .git(&["show-ref", "refs/trail-remotes/fork/config"])
            .contains("refs/trail-remotes/fork/config")
    );
}

#[test]
fn init_then_sync_publishes_config_even_when_there_are_no_tasks_to_push() {
    let local = Trail::initialized();
    let upstream = bare_remote(&local, "origin");
    let fresh = Trail::default();
    fresh.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);

    let report = local.json(&["sync"]);

    assert_eq!(report["remote"], "origin");
    assert_eq!(report["joined"], false);
    assert_eq!(report["pushed"], 1);
    let local_refs = store_refs(&local, &local.dir);
    assert_eq!(store_refs(&local, &upstream), local_refs);
    assert_eq!(fresh.json(&["sync"])["joined"], true);
    assert_eq!(store_refs(&fresh, &fresh.dir), local_refs);
    assert_eq!(fresh.json(&["task", "list"]), serde_json::json!([]));
}

fn new_task(trail: &Trail, title: &str) -> String {
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    trail.json(&["task", "create", "-p", "APP", "-t", title])["key"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn bare_remote(trail: &Trail, name: &str) -> std::path::PathBuf {
    let remote = trail.fixture.bare_repo(name);
    trail.git(&["remote", "add", name, remote.to_str().unwrap()]);
    remote
}

fn store_refs(trail: &Trail, path: &Path) -> Vec<u8> {
    trail
        .fixture
        .git(
            path,
            &[
                "for-each-ref",
                "--format=%(refname) %(objectname)",
                "refs/trail/",
            ],
        )
        .stdout
}
