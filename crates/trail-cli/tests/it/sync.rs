use std::{fs, os::unix::fs::PermissionsExt, path::Path};

use trail_id::EntityId;
use trail_op::{EntityType, Record};
use trail_testkit::append_records_on;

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
fn a_rejected_edit_fails_a_sync_before_it_integrates_or_pushes() {
    let local = Trail::initialized();
    let upstream = bare_remote(&local, "origin");
    let task = new_task(&local, "First");
    local.ok(&["sync"]);
    let peer = Trail::default();
    peer.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    peer.ok(&["sync"]);
    peer.ok(&["task", "update", &task, "--priority", "HIGH"]);
    peer.ok(&["sync"]);
    fs::write(
        local.dir.join(format!(".trail/tasks/APP/{task}.md")),
        "invalid page",
    )
    .unwrap();
    let before = store_refs(&local, &local.dir);

    let result = local.run(&["sync"]);

    assert_eq!(result.code, 1, "{}", result.stderr);
    assert!(result.stdout.is_empty());
    assert!(
        result
            .stderr
            .contains("Couldn't import an edit to a task file"),
        "{}",
        result.stderr
    );
    assert_eq!(store_refs(&local, &local.dir), before);
    local.ok(&["sync"]);
    assert_eq!(local.json(&["task", "show", &task])["priority"], "HIGH");
}

#[test]
fn a_sync_does_not_move_to_a_remote_history_that_has_no_create() {
    let ours = Trail::initialized();
    let upstream = bare_remote(&ours, "origin");
    new_task(&ours, "First");
    ours.ok(&["sync"]);
    let theirs = Trail::default();
    theirs.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    theirs.ok(&["sync"]);
    let entity = format!("zz{}", "0".repeat(50));
    let record = Record::parse(
        format!(r#"{{"author":"{entity}","entity":"{entity}","lamport":2,"nonce":"00000000000000000000000000","op":"set_body","payload":{{"body":"x"}},"source":"command","ts":1,"type":"task","v":1}}"#)
            .as_bytes(),
    )
    .unwrap();
    append_records_on(|| theirs.backend(), EntityType::Task, &[record]);
    theirs.git(&["push", "origin", "refs/trail/*:refs/trail/*"]);
    let before = store_refs(&ours, &ours.dir);

    let result = ours.run(&["sync"]);

    assert_eq!(result.code, 1, "{}", result.stderr);
    assert!(
        result.stderr.contains(&format!(
            "Error: Trail data is damaged: the history of item {entity} from the Git remote isn't valid\n"
        )),
        "{}",
        result.stderr
    );
    assert_eq!(store_refs(&ours, &ours.dir), before);
    ours.ok(&["task", "list"]);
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

#[test]
fn a_remote_with_trail_refs_but_no_config_cannot_be_joined_or_overwritten() {
    let local = Trail::initialized();
    let upstream = bare_remote(&local, "origin");
    new_task(&local, "Local");
    local.git(&["push", "origin", "refs/trail/tasks"]);
    let remote_before = store_refs(&local, &upstream);
    let local_before = store_refs(&local, &local.dir);
    let fresh = Trail::default();
    fresh.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);

    for trail in [&local, &fresh] {
        let result = trail.run(&["sync"]);
        assert_eq!(result.code, 1, "{}", result.stderr);
        assert!(result.stdout.is_empty());
        assert!(
            result
                .stderr
                .contains("holds Trail data without Git ref `refs/trail/config`"),
            "{}",
            result.stderr
        );
    }

    assert_eq!(store_refs(&local, &upstream), remote_before);
    assert_eq!(store_refs(&local, &local.dir), local_before);
    assert!(store_refs(&fresh, &fresh.dir).is_empty());
}

#[test]
fn a_deleted_remote_ref_is_republished_and_never_deletes_local_data() {
    let local = Trail::initialized();
    let upstream = bare_remote(&local, "origin");
    new_task(&local, "First");
    local.ok(&["sync"]);
    let before = store_refs(&local, &local.dir);
    assert_eq!(store_refs(&local, &upstream), before);
    local
        .fixture
        .git(&upstream, &["update-ref", "-d", "refs/trail/tasks"]);
    local.git(&[
        "update-ref",
        "refs/trail-remotes/origin/tasks",
        "refs/trail/tasks",
    ]);

    let report = local.json(&["sync"]);

    assert_eq!(report["pushed"], 1);
    assert_eq!(store_refs(&local, &upstream), before);
    assert_eq!(store_refs(&local, &local.dir), before);
}

#[test]
fn an_up_to_date_sync_does_not_rebuild_a_missing_operation_index() {
    let trail = Trail::initialized();
    bare_remote(&trail, "origin");
    new_task(&trail, "First");
    trail.ok(&["sync"]);
    let index = trail.dir.join(".git/trail/opindex");
    fs::remove_file(&index).unwrap();

    let report = trail.json(&["sync"]);

    assert_eq!(report["integrated"], 0);
    assert_eq!(report["pushed"], 0);
    assert!(!index.exists());
}

#[test]
fn a_failed_index_save_warns_once_even_when_sync_imports_and_integrates() {
    let local = Trail::initialized();
    let upstream = bare_remote(&local, "origin");
    let task = new_task(&local, "First");
    local.ok(&["sync"]);
    let other = Trail::default();
    other.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    other.ok(&["sync"]);
    other.ok(&["project", "create", "OTHER", "--name", "Other"]);
    other.ok(&["sync"]);
    let file = local.dir.join(format!(".trail/tasks/APP/{task}.md"));
    let edited = fs::read_to_string(&file)
        .unwrap()
        .replace("title: First", "title: Changed locally");
    fs::write(&file, edited).unwrap();
    let index = local.dir.join(".git/trail/opindex");
    fs::remove_file(&index).unwrap();
    fs::create_dir(&index).unwrap();

    let run = local.run(&["sync"]);

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(
        run.stderr
            .matches("Warning: Couldn't save Trail's local history index")
            .count(),
        1,
        "{}",
        run.stderr
    );
    assert_eq!(
        local.json(&["task", "show", &task])["title"],
        "Changed locally"
    );
    assert_eq!(local.json(&["project", "show", "OTHER"])["name"], "Other");
}

#[test]
fn adoption_and_fast_forward_record_tips_in_dependency_order() {
    let local = Trail::initialized();
    let upstream = bare_remote(&local, "origin");
    let task = new_task(&local, "First");
    local.ok(&["sync"]);
    let fresh = Trail::default();
    fresh.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    let index = fresh.dir.join(".git/trail/opindex");

    fresh.ok(&["sync"]);

    let adopted = fs::read_to_string(&index).unwrap();
    let tips: Vec<_> = adopted
        .lines()
        .filter_map(|line| line.strip_prefix("T "))
        .collect();
    assert_eq!(
        tips.iter()
            .map(|line| line.split_whitespace().next().unwrap())
            .collect::<Vec<_>>(),
        ["identity", "project", "task"]
    );
    local.ok(&["task", "update", &task, "--priority", "HIGH"]);
    local.ok(&["sync"]);
    let expected = local.git(&["rev-parse", "refs/trail/tasks"]);

    fresh.ok(&["sync"]);

    let index = fs::read_to_string(index).unwrap();
    assert!(
        index
            .lines()
            .any(|line| line == format!("T task {expected}"))
    );
}

#[test]
fn a_partly_rejected_push_reports_what_shared_and_does_not_retry() {
    let local = Trail::initialized();
    let upstream = bare_remote(&local, "origin");
    let task = new_task(&local, "First");
    local.ok(&["sync"]);
    let rival = Trail::default();
    rival.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    rival.ok(&["sync"]);
    rival.ok(&["task", "update", &task, "--desc", "Rival change"]);
    rival.git(&["push", "origin", "refs/trail/tasks:refs/race/tasks"]);
    let rival_tip = rival.git(&["rev-parse", "refs/trail/tasks"]);
    local.ok(&["task", "update", &task, "--priority", "HIGH"]);
    local.ok(&["project", "create", "EXTRA", "--name", "Extra"]);
    let project_tip = local.git(&["rev-parse", "refs/trail/projects"]);
    let calls = local.fixture.root().join("calls");
    let hook = local.fixture.root().join("receive");
    executable(
        &hook,
        &format!(
            "printf 'push\\n' >> '{}'\ngit --git-dir=\"$1\" update-ref refs/trail/tasks {rival_tip}\nexec git receive-pack \"$@\"",
            calls.display()
        ),
    );
    local.git(&[
        "config",
        "remote.origin.receivepack",
        hook.to_str().unwrap(),
    ]);
    executable(
        &upstream.join("hooks/pre-receive"),
        "echo 'Accepted the project update' >&2",
    );

    let result = local.run(&["-f", "json", "sync"]);

    assert_eq!(result.code, 1, "{}", result.stderr);
    assert!(result.stdout.is_empty());
    assert_eq!(
        result.stderr,
        concat!(
            "Error: Git remote `origin` didn't accept all Trail changes\n",
            "Caused by:\n",
            "1: Git ref `refs/trail/tasks`: [rejected] (fetch first)\n",
            "2: remote: Accepted the project update\n",
            "Shared Git ref `refs/trail/projects`.\n",
            "Hint: Git remote `origin` changed. Run `trail sync origin` again to bring in its changes.\n",
        )
    );
    assert_eq!(fs::read_to_string(calls).unwrap(), "push\n");
    let after = String::from_utf8(store_refs(&local, &upstream)).unwrap();
    assert!(
        after.contains(&format!("refs/trail/tasks {rival_tip}")),
        "{after}"
    );
    assert!(
        after.contains(&format!("refs/trail/projects {project_tip}")),
        "{after}"
    );
}

#[test]
fn a_failed_fetch_prints_the_git_diagnostic_without_json_output() {
    let local = Trail::initialized();
    local.git(&["remote", "add", "origin", "../missing.git"]);

    let result = local.run(&["-f", "json", "sync"]);

    assert_eq!(result.code, 1, "{}", result.stderr);
    assert!(result.stdout.is_empty());
    assert!(
        result
            .stderr
            .contains("Couldn't fetch Trail data from Git remote `origin`"),
        "{}",
        result.stderr
    );
    assert!(
        result
            .stderr
            .contains("fatal: '../missing.git' does not appear to be a git repository"),
        "{}",
        result.stderr
    );
}

#[test]
fn a_remote_hook_refusal_keeps_the_servers_reason_instead_of_a_retry_hint() {
    let local = Trail::initialized();
    let upstream = bare_remote(&local, "origin");
    executable(
        &upstream.join("hooks/pre-receive"),
        "echo 'Ask a maintainer' >&2; exit 1",
    );

    let result = local.run(&["sync"]);

    assert_eq!(result.code, 1, "{}", result.stderr);
    assert!(result.stdout.is_empty());
    assert!(
        result
            .stderr
            .contains("Git ref `refs/trail/config`: [remote rejected] (pre-receive hook declined)"),
        "{}",
        result.stderr
    );
    assert!(
        result.stderr.contains("remote: Ask a maintainer"),
        "{}",
        result.stderr
    );
    assert!(!result.stderr.contains("changed. Run"), "{}", result.stderr);
    assert!(store_refs(&local, &upstream).is_empty());
}

#[test]
fn a_two_sided_newer_log_refuses_the_merge_before_moving_or_pushing() {
    let (ours, theirs, upstream, _, unknown) = unknown_history();
    append_records_on(
        || ours.backend(),
        EntityType::Task,
        &[unknown_edit(unknown, "ours")],
    );
    append_records_on(
        || theirs.backend(),
        EntityType::Task,
        &[unknown_edit(unknown, "theirs")],
    );
    theirs.ok(&["sync"]);
    let local_before = store_refs(&ours, &ours.dir);
    let remote_before = store_refs(&ours, &upstream);

    let result = ours.run(&["sync"]);

    assert_eq!(result.code, 1, "{}", result.stderr);
    assert!(result.stdout.is_empty());
    assert!(
        result.stderr.contains(&format!(
            "Can't merge future {unknown}: it has changes from a newer version of Trail"
        )),
        "{}",
        result.stderr
    );
    assert_eq!(
        result.stderr.matches("Hint: Update Trail.").count(),
        1,
        "{}",
        result.stderr
    );
    assert_eq!(store_refs(&ours, &ours.dir), local_before);
    assert_eq!(store_refs(&ours, &upstream), remote_before);
}

#[test]
fn sync_records_and_indexes_the_conflict_found_in_a_two_sided_merge() {
    let ours = Trail::initialized();
    let upstream = bare_remote(&ours, "origin");
    let task = new_task(&ours, "First");
    ours.ok(&["sync"]);
    let theirs = Trail::default();
    theirs.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    theirs.ok(&["sync"]);
    ours.ok(&["task", "update", &task, "--priority", "HIGH"]);
    theirs.ok(&["task", "update", &task, "--priority", "LOW"]);
    theirs.ok(&["sync"]);

    ours.ok(&["sync"]);

    let shown = ours.json(&["task", "show", &task]);
    assert_eq!(shown["conflicts"].as_array().unwrap().len(), 1);
    let history = ours.json(&["task", "history", &task]);
    let conflict = history
        .as_array()
        .unwrap()
        .iter()
        .find(|change| change["op"] == "conflict")
        .unwrap();
    assert_eq!(conflict["source"], "merge");
    let tip = ours.git(&["rev-parse", "refs/trail/tasks"]);
    let id = conflict["id"].as_str().unwrap();
    let index = fs::read_to_string(ours.dir.join(".git/trail/opindex")).unwrap();
    assert!(index.lines().any(|line| line == format!("I {id} {tip}")));
}

#[test]
fn a_one_sided_newer_log_is_grafted_without_a_newer_version_error() {
    let (ours, theirs, _, task, unknown) = unknown_history();
    append_records_on(
        || theirs.backend(),
        EntityType::Task,
        &[unknown_edit(unknown, "theirs")],
    );
    let newer_tree = theirs.git(&["rev-parse", "refs/trail/tasks:future"]);
    theirs.ok(&["sync"]);
    ours.ok(&["task", "update", &task, "--priority", "HIGH"]);

    ours.ok(&["sync"]);

    assert_eq!(
        ours.git(&["rev-parse", "refs/trail/tasks:future"]),
        newer_tree
    );
    assert_eq!(ours.json(&["task", "show", &task])["priority"], "HIGH");
}

fn unknown_history() -> (Trail, Trail, std::path::PathBuf, String, EntityId) {
    let theirs = Trail::initialized();
    let upstream = bare_remote(&theirs, "origin");
    let task = new_task(&theirs, "First");
    let create =
        Record::parse(br#"{"lamport":1,"op":"create","payload":{},"type":"future","v":1}"#)
            .unwrap();
    let unknown = create.entity();
    append_records_on(|| theirs.backend(), EntityType::Task, &[create]);
    theirs.ok(&["sync"]);
    let ours = Trail::default();
    ours.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    ours.ok(&["sync"]);
    (ours, theirs, upstream, task, unknown)
}

fn unknown_edit(entity: EntityId, value: &str) -> Record {
    let bytes = format!(
        r#"{{"entity":"{entity}","lamport":2,"op":"set_body","payload":{{"body":"{value}"}},"type":"future","v":1}}"#
    );
    Record::parse(bytes.as_bytes()).unwrap()
}

pub(super) fn executable(path: &Path, script: &str) {
    fs::write(path, format!("#!/bin/sh\nset -eu\n{script}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

pub(super) fn new_task(trail: &Trail, title: &str) -> String {
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    trail.json(&["task", "create", "-p", "APP", "-t", title])["key"]
        .as_str()
        .unwrap()
        .to_owned()
}

pub(super) fn bare_remote(trail: &Trail, name: &str) -> std::path::PathBuf {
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
