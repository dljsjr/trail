use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
};

use trail_jcs::Value;
use trail_nonce::Nonce;
use trail_op::{Author, EntityType, OpKind, Operation, OperationData, Origin, Record, Subject};
use trail_testkit::{append_records, append_unchecked_record};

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
fn sync_fetches_from_a_named_remote_then_trail_fetch_then_origin() {
    let trail = Trail::default();
    bare_remote(&trail, "fork");
    bare_remote(&trail, "origin");
    trail.git(&["config", "trail.fetch", "fork"]);

    let configured = trail.run(&["sync", "--push"]);
    let explicit = trail.run(&["sync", "origin"]);
    trail.git(&["config", "--unset", "trail.fetch"]);
    let default = trail.run(&["sync", "--push"]);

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
fn ordinary_commands_leave_old_markdown_untouched() {
    let local = Trail::initialized();
    let upstream = bare_remote(&local, "origin");
    let task = new_task(&local, "First");
    let other = local.json(&["task", "create", "-p", "APP", "-t", "Second"]);
    let other = other["key"].as_str().unwrap();
    let original = local.json(&["task", "show", &task]);
    local.ok(&["sync", "--push"]);
    let peer = Trail::default();
    peer.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    peer.ok(&["sync"]);
    peer.ok(&["task", "update", &task, "--priority", "HIGH"]);
    peer.ok(&["sync", "--push"]);

    let old = local.dir.join(".trail/tasks");
    let task_file = old.join(format!("APP/{task}.md"));
    let deleted = old.join(format!("APP/{other}.md"));
    let project_file = old.join("APP/PROJECT.md");
    let rejected = old.join(".rejected/old-draft.md");
    let old_ignore = old.join(".gitignore");
    fs::create_dir_all(old.join("APP")).unwrap();
    fs::create_dir_all(old.join(".rejected")).unwrap();
    let task_bytes = format!(
        "---\ntitle: Old edited title\nproject: APP\nkind: TASK\nstatus: NOT STARTED\npriority: MEDIUM\nassignee: UNASSIGNED\nreporter: Test User\ncreated_at: {}\nupdated_at: {}\n---\n",
        original["created_at"].as_str().unwrap(),
        original["updated_at"].as_str().unwrap(),
    );
    let preserved = [
        (&task_file, task_bytes.as_bytes()),
        (&project_file, b"An old project file".as_slice()),
        (&old_ignore, b"# Keep this old ignore file\n*\n".as_slice()),
        (&rejected, b"A rejected edit from an old Trail".as_slice()),
    ];
    for (path, bytes) in preserved {
        fs::write(path, bytes).unwrap();
    }
    fs::write(&deleted, b"An old task file").unwrap();
    fs::remove_file(&deleted).unwrap();

    assert_eq!(local.json(&["task", "show", &task]), original);
    assert_eq!(
        local
            .json(&["task", "history", &task])
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(local.json(&["task", "list"]).as_array().unwrap().len(), 2);
    assert_eq!(
        local
            .json(&["task", "list", "-q", "Edited"])
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(local.json(&["project", "show", "APP"])["name"], "App");
    assert_eq!(local.json(&["project", "list"])[0]["name"], "App");
    let report = local.json(&["sync"]);
    assert_eq!(report["integrated"], 1);
    let updated = local.json(&["task", "update", &task, "--desc", "Current body"]);
    assert_eq!(updated["title"], "First");
    assert_eq!(updated["priority"], "HIGH");
    assert_eq!(updated["body"], "Current body");
    assert!(!deleted.exists());
    for (path, bytes) in preserved {
        assert_eq!(fs::read(path).unwrap(), bytes, "{} changed", path.display());
    }
    assert!(!peer.dir.join(".trail").exists());
}

#[test]
fn a_sync_does_not_move_to_a_remote_history_that_has_no_create() {
    let ours = Trail::initialized();
    let upstream = bare_remote(&ours, "origin");
    new_task(&ours, "First");
    ours.ok(&["sync", "--push"]);
    let theirs = Trail::default();
    theirs.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    theirs.ok(&["sync", "--push"]);
    let entity = format!("zz{}", "0".repeat(50));
    let record = Record::parse(
        format!(r#"{{"author":"{entity}","entity":"{entity}","lamport":2,"nonce":"00000000000000000000000000","op":"set_body","payload":{{"body":"x"}},"source":"command","ts":1,"type":"task","v":1}}"#)
            .as_bytes(),
    )
    .unwrap();
    append_records(|| theirs.backend(), &[record]);
    theirs.git(&["push", "origin", "refs/trail/*:refs/trail/*"]);
    let before = store_refs(&ours, &ours.dir);

    let result = ours.run(&["sync", "--push"]);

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
fn sync_rejects_a_remote_change_to_an_unknown_field_before_moving_refs() {
    for diverged in [false, true] {
        let ours = Trail::initialized();
        let upstream = bare_remote(&ours, "origin");
        let key = new_task(&ours, "First");
        ours.ok(&["sync", "--push"]);
        let theirs = Trail::default();
        theirs.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
        theirs.ok(&["sync"]);
        if diverged {
            ours.ok(&["task", "update", &key, "--priority", "HIGH"]);
        }
        let bad = append_unknown_task_field(&theirs, &key);
        theirs.git(&["push", "origin", "refs/trail/data:refs/trail/data"]);
        let before = store_refs(&ours, &ours.dir);

        let result = ours.run(&["sync"]);

        assert_eq!(result.code, 1, "diverged = {diverged}: {}", result.stderr);
        assert!(result.stdout.is_empty());
        let entity = bad.entity();
        let message = format!(
            "Trail data is damaged: the history of item {entity} from the Git remote isn't valid"
        );
        assert!(
            result.stderr.starts_with(&format!("Error: {message}\n")),
            "{}",
            result.stderr
        );
        assert!(
            result
                .stderr
                .contains(&format!("Change {} has invalid data", bad.id())),
            "{}",
            result.stderr
        );
        assert!(
            result.stderr.contains("Unknown field `unlisted`"),
            "{}",
            result.stderr
        );
        assert_eq!(store_refs(&ours, &ours.dir), before);
        ours.ok(&["task", "show", &key]);
    }
}

pub(super) fn append_unknown_task_field(trail: &Trail, key: &str) -> Record {
    let task = trail.json(&["task", "show", key]);
    let entity = task["id"].as_str().unwrap().parse().unwrap();
    let author = task["reporter"]["id"].as_str().unwrap().parse().unwrap();
    let payload =
        trail_payload::encode_set_field("unlisted".parse().unwrap(), Value::String("No".into()))
            .unwrap();
    let record = Operation::new(
        EntityType::Task,
        OpKind::SetField,
        Subject::Change(entity),
        Origin::Command {
            nonce: Nonce::generate().unwrap(),
            author: Author::Identity(author),
        },
        OperationData {
            lamport: 2_u64.try_into().unwrap(),
            resolves: Default::default(),
            ts: 1_u64.try_into().unwrap(),
            payload,
        },
    )
    .unwrap()
    .encode()
    .unwrap();
    append_records(|| trail.backend(), std::slice::from_ref(&record));
    record
}

#[test]
fn sync_without_push_publishes_nothing() {
    let trail = Trail::initialized();
    let upstream = bare_remote(&trail, "origin");
    new_task(&trail, "Only here");

    trail.ok(&["sync"]);

    assert!(store_refs(&trail, &upstream).is_empty());
}

#[test]
fn sync_push_publishes_to_trail_push_alone() {
    let trail = Trail::initialized();
    let origin = bare_remote(&trail, "origin");
    let fork = bare_remote(&trail, "fork");
    trail.git(&["config", "trail.push", "fork"]);

    trail.ok(&["sync", "--push"]);

    assert_eq!(store_refs(&trail, &fork), store_refs(&trail, &trail.dir));
    assert!(store_refs(&trail, &origin).is_empty());
}

/// A repository whose Trail data both `upstream` and `fork` hold, with a task
/// that only each of them has.
/// The repositories that own the remotes keep them alive.
fn two_remotes() -> ([Trail; 2], std::path::PathBuf, std::path::PathBuf) {
    let owner = Trail::initialized();
    let upstream = bare_remote(&owner, "origin");
    new_task(&owner, "Shared");
    owner.ok(&["sync", "--push"]);
    let contributor = Trail::default();
    contributor.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    contributor.ok(&["sync"]);
    let fork = bare_remote(&contributor, "fork");
    contributor.ok(&["task", "create", "-p", "APP", "-t", "From the fork"]);
    contributor.git(&["config", "trail.push", "fork"]);
    contributor.ok(&["sync", "--push"]);
    owner.ok(&["task", "create", "-p", "APP", "-t", "From upstream"]);
    owner.ok(&["sync", "--push"]);
    ([owner, contributor], upstream, fork)
}

fn receives_both(upstream: &Path, fork: &Path) -> Trail {
    let trail = Trail::default();
    trail.git(&["remote", "add", "upstream", upstream.to_str().unwrap()]);
    trail.git(&["remote", "add", "fork", fork.to_str().unwrap()]);
    trail.git(&["config", "--add", "trail.fetch", "upstream"]);
    trail.git(&["config", "--add", "trail.fetch", "fork"]);
    trail
}

fn titles(trail: &Trail) -> Vec<String> {
    let mut titles: Vec<_> = trail
        .json(&["task", "list"])
        .as_array()
        .unwrap()
        .iter()
        .map(|task| task["title"].as_str().unwrap().to_owned())
        .collect();
    titles.sort();
    titles
}

#[test]
fn sync_fetches_from_every_trail_fetch_remote_and_pushes_none() {
    let (_owner, upstream, fork) = two_remotes();
    let trail = receives_both(&upstream, &fork);
    let before = [store_refs(&trail, &upstream), store_refs(&trail, &fork)];

    let synced = trail.json(&["sync"]);

    assert_eq!(titles(&trail), ["From the fork", "From upstream", "Shared"]);
    assert_eq!(synced["fetched"], serde_json::json!(["upstream", "fork"]));
    assert!(synced.get("pushed_to").is_none(), "{synced}");
    assert_eq!(
        [store_refs(&trail, &upstream), store_refs(&trail, &fork)],
        before
    );
}

#[test]
fn an_unwritable_lookup_index_warns_once_after_a_join_and_a_merge() {
    let (_owners, upstream, fork) = two_remotes();
    let trail = receives_both(&upstream, &fork);
    let state = trail.dir.join(".git/trail");
    fs::create_dir_all(&state).unwrap();
    let cache = state.join("cache");
    fs::write(&cache, b"not a directory").unwrap();

    let result = trail.run(&["-f", "json", "sync"]);

    assert_eq!(result.code, 0, "{}", result.stderr);
    let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(
        report,
        serde_json::json!({"fetched": ["upstream", "fork"], "joined": true, "integrated": 2, "pushed": 0})
    );
    assert_eq!(titles(&trail), ["From the fork", "From upstream", "Shared"]);
    let warning = format!(
        "Warning: Couldn't save Trail's local read cache: {}",
        cache.join("index").display()
    );
    assert_eq!(result.stderr.lines().next(), Some(warning.as_str()));
    assert_eq!(result.stderr.matches("Warning:").count(), 1);
    assert_eq!(fs::read(cache).unwrap(), b"not a directory");
}

#[test]
fn a_rejected_later_remote_does_not_publish_the_intermediate_lookup_index() {
    let ([owner, contributor], upstream, fork) = two_remotes();
    let trail = receives_both(&upstream, &fork);
    trail.ok(&["sync", "upstream"]);
    let index = trail.dir.join(".git/trail/cache/index");
    let prior = fs::File::open(&index).unwrap();
    let saved = fs::read(&index).unwrap();
    let before = trail.git(&["rev-parse", "refs/trail/data"]);
    owner.ok(&["task", "create", "-p", "APP", "-t", "Valid incoming task"]);
    owner.ok(&["sync", "--push"]);
    let task = contributor.json(&["task", "create", "-p", "APP", "-t", "Damaged task"]);
    let bad = append_unknown_task_field(&contributor, task["key"].as_str().unwrap());
    contributor.git(&["push", "--quiet", "fork", "refs/trail/data:refs/trail/data"]);

    let result = trail.run(&["sync"]);

    assert_eq!(result.code, 1, "{}", result.stderr);
    assert!(result.stdout.is_empty());
    assert!(
        result.stderr.contains("Unknown field `unlisted`"),
        "{}",
        result.stderr
    );
    assert!(
        result.stderr.contains(&bad.id().to_string()),
        "{}",
        result.stderr
    );
    let after = trail.git(&["rev-parse", "refs/trail/data"]);
    assert_ne!(after, before);
    assert_eq!(after, owner.git(&["rev-parse", "refs/trail/data"]));
    assert_eq!(
        fs::metadata(&index).unwrap().ino(),
        prior.metadata().unwrap().ino()
    );
    assert_eq!(fs::read(index).unwrap(), saved);
}

#[test]
fn a_named_remote_is_fetched_in_place_of_trail_fetch() {
    let (_owners, upstream, fork) = two_remotes();
    let trail = Trail::default();
    trail.git(&["remote", "add", "upstream", upstream.to_str().unwrap()]);
    trail.git(&["remote", "add", "fork", fork.to_str().unwrap()]);
    trail.git(&["config", "trail.fetch", "missing"]);
    trail.git(&["config", "trail.push", "fork"]);
    let before = store_refs(&trail, &fork);

    trail.ok(&["sync", "upstream"]);

    assert_eq!(titles(&trail), ["From upstream", "Shared"]);
    assert_eq!(store_refs(&trail, &fork), before);
}

#[test]
fn a_fetched_remote_with_other_data_stops_a_sync_before_any_change() {
    let (_owner, upstream, _) = two_remotes();
    let trail = Trail::default();
    trail.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    trail.ok(&["sync"]);
    let foreign = Trail::initialized();
    let other = bare_remote(&foreign, "origin");
    foreign.ok(&["sync", "--push"]);
    trail.git(&["remote", "add", "other", other.to_str().unwrap()]);
    trail.git(&["config", "--add", "trail.fetch", "origin"]);
    trail.git(&["config", "--add", "trail.fetch", "other"]);
    let origin = Trail::default();
    origin.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    origin.ok(&["sync"]);
    origin.ok(&["task", "create", "-p", "APP", "-t", "News"]);
    origin.ok(&["sync", "--push"]);
    let before = store_refs(&trail, &trail.dir);

    let result = trail.run(&["sync"]);

    assert_eq!(result.code, 1, "{}", result.stderr);
    assert!(
        result.stderr.contains("Can't sync with Git remote `other`"),
        "{}",
        result.stderr
    );
    assert_eq!(store_refs(&trail, &trail.dir), before);
}

#[test]
fn a_rejected_push_to_a_remote_that_is_not_fetched_says_how_to_bring_it_in() {
    let (_owners, upstream, fork) = two_remotes();
    let trail = Trail::default();
    trail.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    trail.git(&["remote", "add", "fork", fork.to_str().unwrap()]);
    trail.git(&["config", "trail.push", "fork"]);
    trail.ok(&["sync"]);

    let rejected = trail.run(&["sync", "--push"]);

    assert_eq!(rejected.code, 1, "{}", rejected.stderr);
    assert!(
        rejected
            .stderr
            .contains("Run `trail sync fork --push` to bring in its changes and share yours."),
        "{}",
        rejected.stderr
    );
    trail.ok(&["sync", "fork", "--push"]);
    assert_eq!(store_refs(&trail, &fork), store_refs(&trail, &trail.dir));
}

#[test]
fn a_leftover_trail_remote_setting_stops_a_sync_and_says_what_replaced_it() {
    let trail = Trail::initialized();
    bare_remote(&trail, "origin");
    trail.git(&["config", "trail.remote", "origin"]);

    let result = trail.run(&["sync"]);

    assert_eq!(result.code, 1, "{}", result.stderr);
    assert_eq!(
        result.stderr,
        "Error: Git setting `trail.remote` has been replaced by `trail.fetch` and `trail.push`\nHint: Remove it, then run `git config trail.fetch origin` and `git config trail.push origin`.\n"
    );
}

#[test]
fn a_bad_remote_name_in_a_sync_setting_names_the_setting() {
    let trail = Trail::initialized();
    for (key, value) in [
        ("trail.fetch", "upstream, origin"),
        ("trail.push", "bad name"),
    ] {
        trail.git(&["config", key, value]);

        let result = trail.run(&["sync", "--push"]);

        assert_eq!(result.code, 1, "{}", result.stderr);
        assert!(
            result.stderr.starts_with(&format!(
                "Error: Git setting `{key}` isn't a valid remote name\n"
            )),
            "{}",
            result.stderr
        );
        trail.git(&["config", "--unset", key]);
    }
}

#[test]
fn a_foreign_store_refusal_does_not_change_either_store() {
    let local = Trail::initialized();
    let upstream = bare_remote(&local, "fork");
    let foreign = Trail::initialized();
    new_task(&foreign, "From the remote");
    foreign.git(&[
        "push",
        upstream.to_str().unwrap(),
        "refs/trail/*:refs/trail/*",
    ]);
    new_task(&local, "Only here");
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
    assert!(
        local
            .git(&["show-ref", "refs/trail-remotes/fork/data"])
            .contains("refs/trail-remotes/fork/data")
    );
}

#[test]
fn init_then_sync_publishes_config_even_when_there_are_no_tasks_to_push() {
    let local = Trail::initialized();
    let upstream = bare_remote(&local, "origin");
    let fresh = Trail::default();
    fresh.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);

    let report = local.json(&["sync", "--push"]);

    assert_eq!(report["fetched"], serde_json::json!(["origin"]));
    assert_eq!(report["pushed_to"], "origin");
    assert_eq!(report["joined"], false);
    assert_eq!(report["pushed"], 1);
    let local_refs = store_refs(&local, &local.dir);
    assert_eq!(store_refs(&local, &upstream), local_refs);
    assert_eq!(fresh.json(&["sync", "--push"])["joined"], true);
    assert_eq!(store_refs(&fresh, &fresh.dir), local_refs);
    assert_eq!(fresh.json(&["task", "list"]), serde_json::json!([]));
}

#[test]
fn legacy_refs_on_either_side_are_ignored_and_not_published() {
    let local = Trail::initialized();
    let upstream = bare_remote(&local, "origin");
    new_task(&local, "Local");
    local.git(&["push", "origin", "HEAD:refs/trail/tasks"]);
    local.git(&["update-ref", "refs/trail/projects", "HEAD"]);
    let old = store_refs(&local, &upstream);
    let fresh = Trail::default();
    fresh.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);

    let unjoined = fresh.run(&["sync"]);
    assert_eq!(unjoined.code, 1);
    assert!(
        unjoined
            .stderr
            .contains("Neither this repository nor Git remote `origin` has Trail data")
    );
    assert!(store_refs(&fresh, &fresh.dir).is_empty());

    assert_eq!(local.json(&["sync", "--push"])["pushed"], 1);
    let published = store_refs(&local, &upstream);
    assert!(!String::from_utf8_lossy(&published).contains("refs/trail/projects"));
    assert!(published.ends_with(&old));
    assert_eq!(fresh.json(&["sync"])["joined"], true);
    assert_eq!(fresh.json(&["task", "list"]).as_array().unwrap().len(), 1);
}
#[test]
fn a_replaced_store_tip_cannot_drop_a_change_when_trail_writes_and_pushes() {
    let local = Trail::initialized();
    let upstream = bare_remote(&local, "origin");
    let task = new_task(&local, "Base");
    local.ok(&["sync", "--push"]);

    let sibling = Trail::default();
    sibling.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    sibling.ok(&["sync"]);
    sibling.ok(&["task", "update", &task, "--priority", "HIGH"]);
    let replacement = sibling.git(&["rev-parse", "refs/trail/data"]);
    local.git(&[
        "fetch",
        "--quiet",
        "--no-tags",
        sibling.dir.to_str().unwrap(),
        "refs/trail/data:refs/trail-remotes/sibling/data",
    ]);
    local.ok(&["task", "update", &task, "--title", "First update"]);
    local.ok(&["sync", "--push"]);
    let tip = local.git(&["rev-parse", "refs/trail/data"]);

    let witness = Trail::default();
    witness.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    witness.ok(&["sync"]);
    let before = witness.json(&["task", "history", &task]);
    let first_update = &before[1]["id"];
    assert_eq!(before[1]["set"]["title"], "First update");
    local.git(&["replace", &tip, &replacement]);

    local.ok(&["task", "update", &task, "--title", "Second update"]);
    local.ok(&["sync", "--push"]);
    witness.ok(&["sync"]);

    let history = witness.json(&["task", "history", &task]);
    assert_eq!(&history[1]["id"], first_update, "{history}");
    assert_eq!(
        witness.json(&["task", "show", &task])["title"],
        "Second update"
    );
}

#[test]
fn a_replacement_cannot_change_what_a_warm_history_index_merges() {
    let local = Trail::initialized();
    let upstream = bare_remote(&local, "origin");
    let task = new_task(&local, "Base");
    local.ok(&["sync", "--push"]);
    let [replacement, right] = std::array::from_fn(|_| {
        let clone = Trail::default();
        clone.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
        clone.ok(&["sync"]);
        clone
    });
    for (clone, title) in [
        (&local, "Left"),
        (&replacement, "Replacement"),
        (&right, "Right"),
    ] {
        clone.ok(&["task", "update", &task, "--title", title]);
    }
    let tip = local.git(&["rev-parse", "refs/trail/data"]);
    let other = replacement.git(&["rev-parse", "refs/trail/data"]);
    let index = fs::read_to_string(local.dir.join(".git/trail/opindex")).unwrap();
    assert!(index.lines().any(|line| line == format!("T {tip}")));
    local.git(&[
        "fetch",
        "--quiet",
        "--no-tags",
        replacement.dir.to_str().unwrap(),
        "refs/trail/data:refs/trail-remotes/replacement/data",
    ]);
    local.git(&["remote", "add", "right", right.dir.to_str().unwrap()]);
    local.git(&["replace", &tip, &other]);

    local.ok(&["sync", "right"]);

    let task = local.json(&["task", "show", &task]);
    let sides: Vec<_> = task["conflicts"][0]["sides"]
        .as_array()
        .unwrap()
        .iter()
        .map(|side| side["value"].as_str().unwrap())
        .collect();
    assert_eq!(sides, ["Left", "Right"]);
}

#[test]
fn a_replaced_child_still_pushes_as_a_fast_forward() {
    let local = Trail::initialized();
    let upstream = bare_remote(&local, "origin");
    let task = new_task(&local, "Base");
    local.ok(&["sync", "--push"]);
    local.ok(&["task", "update", &task, "--title", "Local child"]);
    let tip = local.git(&["rev-parse", "refs/trail/data"]);
    let tree = local.git(&["rev-parse", "refs/trail/data^{tree}"]);
    let replacement = local.git(&["commit-tree", &tree, "-m", "Replacement without parents"]);
    local.git(&["replace", &tip, &replacement]);

    let result = local.json(&["sync", "--push"]);

    assert_eq!(result["pushed"], 1);
    let remote = local
        .fixture
        .git(&upstream, &["rev-parse", "refs/trail/data"]);
    assert_eq!(String::from_utf8(remote.stdout).unwrap().trim(), tip);
}

#[test]
fn a_deleted_remote_ref_is_republished_and_never_deletes_local_data() {
    let local = Trail::initialized();
    let upstream = bare_remote(&local, "origin");
    new_task(&local, "First");
    local.ok(&["sync", "--push"]);
    let before = store_refs(&local, &local.dir);
    assert_eq!(store_refs(&local, &upstream), before);
    local
        .fixture
        .git(&upstream, &["update-ref", "-d", "refs/trail/data"]);
    local.git(&[
        "update-ref",
        "refs/trail-remotes/origin/data",
        "refs/trail/data",
    ]);

    let report = local.json(&["sync", "--push"]);

    assert_eq!(report["pushed"], 1);
    assert_eq!(store_refs(&local, &upstream), before);
    assert_eq!(store_refs(&local, &local.dir), before);
}

#[test]
fn an_up_to_date_sync_does_not_rebuild_a_missing_operation_index() {
    let trail = Trail::initialized();
    bare_remote(&trail, "origin");
    new_task(&trail, "First");
    trail.ok(&["sync", "--push"]);
    let index = trail.dir.join(".git/trail/opindex");
    fs::remove_file(&index).unwrap();

    let report = trail.json(&["sync", "--push"]);

    assert_eq!(report["integrated"], 0);
    assert_eq!(report["pushed"], 0);
    assert!(!index.exists());
}

#[test]
fn a_failed_history_index_save_warns_once_during_sync() {
    let ([owner, contributor], upstream, fork) = two_remotes();
    let local = receives_both(&upstream, &fork);
    local.ok(&["sync", "upstream"]);
    owner.ok(&["task", "create", "-p", "APP", "-t", "Later upstream task"]);
    owner.ok(&["sync", "--push"]);
    contributor.ok(&["task", "create", "-p", "APP", "-t", "Later fork task"]);
    contributor.ok(&["sync", "--push"]);
    let index = local.dir.join(".git/trail/opindex");
    fs::remove_file(&index).unwrap();
    fs::create_dir(&index).unwrap();

    let run = local.run(&["-f", "json", "sync"]);

    assert_eq!(run.code, 0, "{}", run.stderr);
    let report: serde_json::Value = serde_json::from_str(&run.stdout).unwrap();
    assert_eq!(report["integrated"], 2);
    assert_eq!(
        run.stderr
            .matches("Warning: Couldn't save Trail's local history index")
            .count(),
        1,
        "{}",
        run.stderr
    );
    assert_eq!(
        titles(&local),
        [
            "From the fork",
            "From upstream",
            "Later fork task",
            "Later upstream task",
            "Shared"
        ]
    );
}

#[test]
fn adoption_and_fast_forward_record_the_store_tip() {
    let local = Trail::initialized();
    let upstream = bare_remote(&local, "origin");
    let task = new_task(&local, "First");
    local.ok(&["sync", "--push"]);
    let fresh = Trail::default();
    fresh.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    let index = fresh.dir.join(".git/trail/opindex");

    fresh.ok(&["sync", "--push"]);

    let adopted = fs::read_to_string(&index).unwrap();
    let tips: Vec<_> = adopted
        .lines()
        .filter_map(|line| line.strip_prefix("T "))
        .collect();
    let tip = local.git(&["rev-parse", "refs/trail/data"]);
    assert_eq!(tips, [&tip]);
    local.ok(&["task", "update", &task, "--priority", "HIGH"]);
    local.ok(&["sync", "--push"]);
    let expected = local.git(&["rev-parse", "refs/trail/data"]);

    fresh.ok(&["sync", "--push"]);

    let index = fs::read_to_string(index).unwrap();
    assert!(index.lines().any(|line| line == format!("T {expected}")));
}

#[test]
fn a_push_to_two_urls_succeeds_after_updating_both() {
    let local = Trail::initialized();
    let upstream = bare_remote(&local, "origin");
    let mirror = local.fixture.bare_repo("mirror");
    for dest in [&upstream, &mirror] {
        local.git(&[
            "remote",
            "set-url",
            "--add",
            "--push",
            "origin",
            dest.to_str().unwrap(),
        ]);
    }
    new_task(&local, "For both destinations");

    let report = local.json(&["sync", "--push"]);

    assert_eq!(report["pushed"], 1);
    assert_eq!(report["pushed_to"], "origin");
    let data = store_refs(&local, &local.dir);
    assert_eq!(store_refs(&local, &upstream), data);
    assert_eq!(store_refs(&local, &mirror), data);
}

#[test]
fn a_push_to_two_urls_names_the_one_that_rejected_it() {
    let local = Trail::initialized();
    let upstream = bare_remote(&local, "origin");
    let mirror = local.fixture.bare_repo("mirror");
    let task = new_task(&local, "Shared");
    local.ok(&["sync", "--push"]);
    local.git(&[
        "push",
        "--quiet",
        mirror.to_str().unwrap(),
        "refs/trail/data",
    ]);
    let rival = Trail::default();
    rival.git(&["remote", "add", "origin", mirror.to_str().unwrap()]);
    rival.ok(&["sync"]);
    rival.ok(&["task", "update", &task, "--title", "From the mirror"]);
    rival.ok(&["sync", "--push"]);
    local.ok(&["task", "update", &task, "--title", "From local"]);
    for dest in [&upstream, &mirror] {
        local.git(&[
            "remote",
            "set-url",
            "--add",
            "--push",
            "origin",
            dest.to_str().unwrap(),
        ]);
    }

    let run = local.run(&["-f", "json", "sync", "--push"]);

    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(run.stdout.is_empty());
    assert_eq!(
        run.stderr,
        format!(
            concat!(
                "Error: Git remote `origin` didn't accept the Trail changes\n",
                "Caused by:\n",
                "1: Couldn't push to this URL: {}\n",
                "2: Git ref `refs/trail/data`: [rejected] (fetch first)\n",
                "Hint: Trail fetches only from the remote's fetch URL. Bring the repository at that push URL up to date outside Trail, then retry `trail sync --push`.\n"
            ),
            mirror.display()
        )
    );
    assert_eq!(
        store_refs(&local, &upstream),
        store_refs(&local, &local.dir)
    );
    assert_eq!(store_refs(&local, &mirror), store_refs(&rival, &rival.dir));
}

#[test]
fn a_rejected_push_reports_the_race_and_does_not_retry() {
    let local = Trail::initialized();
    let upstream = bare_remote(&local, "origin");
    let task = new_task(&local, "First");
    local.ok(&["sync", "--push"]);
    let rival = Trail::default();
    rival.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    rival.ok(&["sync", "--push"]);
    rival.ok(&["task", "update", &task, "--desc", "Rival change"]);
    rival.git(&["push", "origin", "refs/trail/data:refs/race/tasks"]);
    let rival_tip = rival.git(&["rev-parse", "refs/trail/data"]);
    local.ok(&["task", "update", &task, "--priority", "HIGH"]);
    local.ok(&["project", "create", "EXTRA", "--name", "Extra"]);
    let calls = local.fixture.root().join("calls");
    let hook = local.fixture.root().join("receive");
    executable(
        &hook,
        &format!(
            "printf 'push\\n' >> '{}'\ngit --git-dir=\"$1\" update-ref refs/trail/data {rival_tip}\nexec git receive-pack \"$@\"",
            calls.display()
        ),
    );
    local.git(&[
        "config",
        "remote.origin.receivepack",
        hook.to_str().unwrap(),
    ]);

    let result = local.run(&["-f", "json", "sync", "--push"]);

    assert_eq!(result.code, 1, "{}", result.stderr);
    assert!(result.stdout.is_empty());
    assert_eq!(
        result.stderr,
        concat!(
            "Error: Git remote `origin` didn't accept the Trail changes\n",
            "Caused by: Git ref `refs/trail/data`: [rejected] (fetch first)\n",
            "Hint: Git remote `origin` changed. Run `trail sync origin --push` to bring in its changes and share yours.\n",
        )
    );
    assert_eq!(fs::read_to_string(calls).unwrap(), "push\n");
    let after = String::from_utf8(store_refs(&local, &upstream)).unwrap();
    assert!(
        after.contains(&format!("refs/trail/data {rival_tip}")),
        "{after}"
    );
}

#[test]
fn a_failed_fetch_prints_the_git_diagnostic_without_json_output() {
    let local = Trail::initialized();
    local.git(&["remote", "add", "origin", "../missing.git"]);

    let result = local.run(&["-f", "json", "sync", "--push"]);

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

    let result = local.run(&["sync", "--push"]);

    assert_eq!(result.code, 1, "{}", result.stderr);
    assert!(result.stdout.is_empty());
    assert!(
        result
            .stderr
            .contains("Git ref `refs/trail/data`: [remote rejected] (pre-receive hook declined)"),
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
fn a_fast_forward_cant_bring_a_history_of_the_wrong_type() {
    let ours = Trail::initialized();
    let upstream = bare_remote(&ours, "origin");
    new_task(&ours, "First");
    ours.ok(&["sync", "--push"]);
    let theirs = Trail::default();
    theirs.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    theirs.ok(&["sync"]);
    let store = trail_store::Store::open(theirs.backend()).unwrap();
    let mut logs = store.snapshot().unwrap().logs(EntityType::Project).unwrap();
    let log = logs.pop().unwrap();
    let create = log.records.first().id();
    trail_testkit::replace_log(
        &theirs.backend(),
        EntityType::Task,
        log.entity,
        log.records.into_vec(),
    );
    theirs.git(&[
        "push",
        "--quiet",
        "origin",
        "refs/trail/data:refs/trail/data",
    ]);
    let before = store_refs(&ours, &ours.dir);

    let result = ours.run(&["sync"]);

    assert_eq!(result.code, 1);
    assert!(result.stdout.is_empty());
    assert_eq!(store_refs(&ours, &ours.dir), before);
    assert_eq!(
        result.stderr,
        format!(
            "Error: Trail data is damaged: the history of item {} from the Git remote isn't valid\nCaused by: Change {create} is for another kind of item\n",
            log.entity
        )
    );
}

#[test]
fn a_merge_cant_bring_a_change_written_for_another_item() {
    let ours = Trail::initialized();
    let upstream = bare_remote(&ours, "origin");
    let key = new_task(&ours, "First");
    let task = ours.json(&["task", "show", &key]);
    let entity = task["id"].as_str().unwrap().parse().unwrap();
    let other = ours.json(&["task", "create", "-p", "APP", "-t", "Second"]);
    let other_id = other["id"].as_str().unwrap();
    let author = task["reporter"]["id"].as_str().unwrap();
    ours.ok(&["sync", "--push"]);
    let theirs = Trail::default();
    theirs.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    theirs.ok(&["sync"]);
    ours.ok(&["task", "update", &key, "--priority", "HIGH"]);
    let nonce = trail_nonce::Nonce::generate().unwrap();
    let stray = format!(
        r#"{{"author":"{author}","entity":"{other_id}","lamport":2,"nonce":"{nonce}","op":"set_body","payload":{{"body":"For the second task"}},"source":"command","ts":0,"type":"task","v":1}}"#
    );
    let record = trail_op::Record::parse(stray.as_bytes()).unwrap();
    append_unchecked_record(
        || theirs.backend(),
        EntityType::Task,
        entity,
        stray.as_bytes(),
    );
    theirs.git(&[
        "push",
        "--quiet",
        "origin",
        "refs/trail/data:refs/trail/data",
    ]);
    let before = store_refs(&ours, &ours.dir);

    let result = ours.run(&["sync"]);

    assert_eq!(result.code, 1);
    assert!(result.stdout.is_empty());
    assert_eq!(store_refs(&ours, &ours.dir), before);
    assert!(
        result
            .stderr
            .contains(&format!("Change {} belongs to another item", record.id())),
        "{}",
        result.stderr
    );
}

#[test]
fn a_two_sided_newer_log_refuses_the_merge_before_moving_or_pushing() {
    let ours = Trail::initialized();
    let upstream = bare_remote(&ours, "origin");
    let key = new_task(&ours, "First");
    let task = ours.json(&["task", "show", &key]);
    let entity = task["id"].as_str().unwrap().parse().unwrap();
    ours.ok(&["sync", "--push"]);
    let theirs = Trail::default();
    theirs.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    theirs.ok(&["sync"]);
    ours.ok(&["task", "update", &key, "--priority", "HIGH"]);
    let future =
        format!(r#"{{"entity":"{entity}","lamport":2,"op":"teleport","type":"task","v":2}}"#);
    append_unchecked_record(
        || theirs.backend(),
        EntityType::Task,
        entity,
        future.as_bytes(),
    );
    theirs.git(&[
        "push",
        "--quiet",
        "origin",
        "refs/trail/data:refs/trail/data",
    ]);
    let local_before = store_refs(&ours, &ours.dir);
    let remote_before = store_refs(&ours, &upstream);

    let result = ours.run(&["sync", "--push"]);

    assert_eq!(result.code, 1, "{}", result.stderr);
    assert!(result.stdout.is_empty());
    assert_eq!(
        result.stderr,
        "Error: Trail data was written by a newer version of Trail\nHint: Update Trail.\n"
    );
    assert_eq!(store_refs(&ours, &ours.dir), local_before);
    assert_eq!(store_refs(&ours, &upstream), remote_before);
}

#[test]
fn sync_records_and_indexes_the_conflict_found_in_a_two_sided_merge() {
    let ours = Trail::initialized();
    let upstream = bare_remote(&ours, "origin");
    let task = new_task(&ours, "First");
    ours.ok(&["sync", "--push"]);
    let theirs = Trail::default();
    theirs.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    theirs.ok(&["sync", "--push"]);
    ours.ok(&["task", "update", &task, "--priority", "HIGH"]);
    theirs.ok(&["task", "update", &task, "--priority", "LOW"]);
    theirs.ok(&["sync", "--push"]);

    ours.ok(&["sync", "--push"]);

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
    let tip = ours.git(&["rev-parse", "refs/trail/data"]);
    let id = conflict["id"].as_str().unwrap();
    let index = fs::read_to_string(ours.dir.join(".git/trail/opindex")).unwrap();
    assert!(index.lines().any(|line| line == format!("I {id} {tip}")));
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

#[test]
fn a_merge_that_has_no_git_email_to_sign_with_shows_the_command_that_sets_it() {
    let behind = Trail::initialized();
    let upstream = bare_remote(&behind, "origin");
    let task = new_task(&behind, "First");
    behind.ok(&["sync", "--push"]);
    let ahead = Trail::default();
    ahead.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    ahead.ok(&["sync", "--push"]);
    ahead.ok(&["task", "update", &task, "--priority", "HIGH"]);
    ahead.ok(&["sync", "--push"]);
    behind.ok(&["task", "update", &task, "--title", "Second"]);
    std::fs::write(
        behind.fixture.root().join("gitconfig"),
        "[user]\n\tname = Test User\n",
    )
    .unwrap();

    let result = behind.run(&["sync"]);

    assert_eq!(result.code, 1, "{}", result.stdout);
    assert_eq!(
        result.stderr,
        "Error: Git setting `user.email` isn't set\nHint: Trail uses your Git name and email as your identity. Run `git config --global user.email \"you@example.com\"`.\n"
    );
}

#[test]
fn a_sync_that_only_moves_forward_needs_no_git_name_or_email() {
    let behind = Trail::initialized();
    let upstream = bare_remote(&behind, "origin");
    let task = new_task(&behind, "First");
    behind.ok(&["sync", "--push"]);
    let ahead = Trail::default();
    ahead.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    ahead.ok(&["sync", "--push"]);
    ahead.ok(&["task", "update", &task, "--priority", "HIGH"]);
    ahead.ok(&["sync", "--push"]);
    std::fs::write(behind.fixture.root().join("gitconfig"), "").unwrap();

    behind.ok(&["sync"]);

    assert_eq!(behind.json(&["task", "show", &task])["priority"], "HIGH");
}

#[test]
fn equal_tip_sync_refuses_preexisting_local_history_damage() {
    let local = Trail::initialized();
    let upstream = bare_remote(&local, "origin");
    let task = new_task(&local, "First");
    let bad = append_unknown_task_field(&local, &task);
    local.git(&["push", "origin", "refs/trail/data:refs/trail/data"]);
    let before = store_refs(&local, &local.dir);
    let read = local.run(&["task", "list"]);
    assert_eq!(read.code, 1);
    assert!(
        read.stderr.starts_with(&format!(
            "Error: Trail data is damaged: the history of item {} isn't valid\n",
            bad.entity()
        )),
        "{}",
        read.stderr
    );
    assert!(
        read.stderr.contains(&bad.id().to_string()),
        "{}",
        read.stderr
    );

    let sync = local.run(&["sync", "--push"]);

    assert_eq!(sync.code, 1);
    assert!(sync.stdout.is_empty());
    assert_eq!(sync.stderr, read.stderr);
    assert_eq!(store_refs(&local, &local.dir), before);
    assert_eq!(store_refs(&local, &upstream), before);
}
