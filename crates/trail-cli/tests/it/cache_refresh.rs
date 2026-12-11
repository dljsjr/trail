use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

use serde_json::Value;
use trail_cache::{Cache, EdgeKind, RowData};
use trail_id::EntityId;
use trail_layout::entity_path;
use trail_nonce::Nonce;
use trail_op::{Author, EntityType, OpKind, Operation, OperationData, Origin, Record, Subject};
use trail_schema::Schema;
use trail_store::Store;
use trail_testkit::{append_records, append_unchecked_record};

use crate::{Run, Trail, compile_preload, sync::bare_remote};

const DATA: &str = "refs/trail/data";

pub(super) struct HiddenObject {
    object: PathBuf,
    hidden: PathBuf,
}

impl HiddenObject {
    fn chunk(trail: &Trail, entity: &str) -> Self {
        Self::by_id(trail, &chunk_id(trail, DATA, entity))
    }

    pub(super) fn by_id(trail: &Trail, id: &str) -> Self {
        let path = format!("objects/{}/{}", &id[..2], &id[2..]);
        let object =
            PathBuf::from(trail.git(&["rev-parse", "--path-format=absolute", "--git-path", &path]));
        let hidden = trail.fixture.root().join(format!("hidden-object-{id}"));
        fs::rename(&object, &hidden).unwrap();
        let chunk = Self { object, hidden };
        let accessible = trail
            .fixture
            .command("git", &trail.dir)
            .args(["cat-file", "-e", id])
            .output()
            .unwrap()
            .status
            .success();
        assert!(!accessible, "Git has another copy of object {id}");
        chunk
    }
}

impl Drop for HiddenObject {
    fn drop(&mut self) {
        fs::rename(&self.hidden, &self.object).unwrap();
    }
}

fn chunk_id(trail: &Trail, rev: &str, entity: &str) -> String {
    let needle = format!("/{entity}/");
    let entries = trail.git(&["ls-tree", "-r", "--format=%(objectname)%x09%(path)", rev]);
    let chunks: Vec<_> = entries
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .filter(|(_, path)| path.contains(&needle))
        .map(|(id, _)| id)
        .collect();
    let [id] = chunks.as_slice() else {
        panic!("expected a single log part for {entity}: {chunks:?}");
    };
    (*id).to_owned()
}

fn trace_sync(trail: &Trail, expected: &str) -> String {
    let scratch = tempfile::tempdir_in(trail.fixture.root()).unwrap();
    let log = scratch.path().join("reads");
    let (preload, library) = compile_preload(
        &trail.fixture,
        scratch.path(),
        include_str!("../fixtures/count-object-opens.c"),
    );

    // Keep even the fetched objects loose so their paths appear in the trace.
    trail.git(&["config", "fetch.unpackLimit", "10000"]);
    let mut command = trail
        .fixture
        .command(env!("CARGO_BIN_EXE_trail"), &trail.dir);
    command
        .arg("sync")
        .env(preload, library)
        .env("TRAIL_TEST_OBJECT_READS", &log);
    let Run {
        code,
        stdout,
        stderr,
    } = Run::of(command);
    assert_eq!((code, stdout.as_str(), stderr.as_str()), (0, expected, ""));
    fs::read_to_string(log).unwrap()
}

fn read_count(trace: &str, id: &str) -> usize {
    let (prefix, suffix) = id.split_at(2);
    let path = format!("{prefix}/{suffix}");
    trace.lines().filter(|line| *line == path).count()
}

#[test]
fn adoption_fills_the_cache_without_rereading_any_history() {
    let (seed, _) = with_app();
    let task = app_task(&seed, "Selected");
    let parent = task["id"].as_str().unwrap();
    seed.ok(&[
        "task",
        "create",
        "-p",
        "APP",
        "-t",
        "Child",
        "--parent",
        parent,
        "--desc",
        "Child body",
    ]);
    append_records(
        || seed.backend(),
        &[set_value(
            EntityType::Task,
            parent.parse().unwrap(),
            task["reporter"]["id"].as_str().unwrap().parse().unwrap(),
            "legacy_keys",
            trail_jcs::Value::Array(vec![trail_jcs::Value::String("OLD-1".into())]),
            2,
        )],
    );
    let peer = unjoined_peer(&seed);
    let entries = seed.git(&["ls-tree", "-r", "--format=%(objectname)%x09%(path)", DATA]);

    let trace = trace_sync(&peer, "Joined the Trail data on Git remote `origin`.\n");

    for (chunk, path) in entries.lines().map(|line| line.split_once('\t').unwrap()) {
        if path != "config.json" {
            assert_eq!(read_count(&trace, chunk), 1, "{path}");
        }
    }
    let cache = peer.dir.join(".git/trail/cache");
    assert!(cache.join("root").is_file(), "join didn't publish a cache");
    assert!(!cache.join("index").exists());
    assert_cache_matches_rebuild(&peer);
    let key = task["key"].as_str().unwrap();
    let shown = peer.json(&["task", "show", key]);
    assert_eq!(shown["title"], "Selected");
}

#[test]
fn fast_forward_reuses_the_incoming_log_and_leaves_unchanged_rows_alone() {
    let (local, _) = with_app();
    let selected = app_task(&local, "Selected");
    let untouched = app_task(&local, "Untouched");
    let peer = unjoined_peer(&local);
    peer.ok(&["sync"]);
    let selected_id = selected["id"].as_str().unwrap();
    peer.ok(&["task", "update", selected_id, "--title", "From sync"]);
    peer.ok(&["sync", "--push"]);
    let incoming = chunk_id(&peer, DATA, selected_id);
    let untouched = chunk_id(&local, DATA, untouched["id"].as_str().unwrap());
    let project_tree = local.git(&["rev-parse", "refs/trail/data:project"]);

    let trace = trace_sync(&local, "Synced Trail data with Git remote `origin`.\n");

    assert_eq!(read_count(&trace, &project_tree), 0);
    assert_eq!(read_count(&trace, &untouched), 0);
    assert_eq!(read_count(&trace, &incoming), 1);
    assert_cache_matches_rebuild(&local);
}

#[test]
fn a_later_source_can_supersede_a_log_checked_during_adoption() {
    let (seed, _) = with_app();
    let task = app_task(&seed, "First title");
    let id = task["id"].as_str().unwrap();
    let peer = unjoined_peer(&seed);
    let later = bare_remote(&seed, "later");
    seed.ok(&["task", "update", id, "--title", "Final title"]);
    seed.git(&["push", "later", "refs/trail/data:refs/trail/data"]);
    peer.git(&["remote", "add", "later", later.to_str().unwrap()]);
    peer.git(&["config", "--add", "trail.fetch", "origin"]);
    peer.git(&["config", "--add", "trail.fetch", "later"]);

    let result = peer.json(&["sync"]);

    assert_eq!(result["joined"], true);
    assert_eq!(result["integrated"], 2);
    assert_cache_matches_rebuild(&peer);
    assert_eq!(peer.json(&["task", "show", id])["title"], "Final title");
}

#[test]
fn equal_tip_sync_reads_no_history_or_lookup_index() {
    let (local, _) = with_app();
    let selected = app_task(&local, "Selected");
    let selected = chunk_id(&local, DATA, selected["id"].as_str().unwrap());
    bare_remote(&local, "origin");
    local.ok(&["sync", "--push"]);

    let trace = trace_sync(
        &local,
        "Trail data is up to date with Git remote `origin`.\n",
    );

    assert_eq!(read_count(&trace, &selected), 0);
    assert!(!local.dir.join(".git/trail/cache/index").exists());
}

#[test]
fn merge_checks_the_combined_history_once_before_publishing() {
    let (local, _) = with_app();
    let selected = app_task(&local, "Selected");
    let untouched = app_task(&local, "Untouched");
    let peer = unjoined_peer(&local);
    peer.ok(&["sync"]);
    let id = selected["id"].as_str().unwrap();
    local.ok(&["task", "update", id, "--priority", "HIGH"]);
    peer.ok(&["task", "update", id, "--title", "From sync"]);
    peer.ok(&["sync", "--push"]);
    let ours = chunk_id(&local, DATA, id);
    let theirs = chunk_id(&peer, DATA, id);
    let untouched = chunk_id(&local, DATA, untouched["id"].as_str().unwrap());
    let project_tree = local.git(&["rev-parse", "refs/trail/data:project"]);

    let trace = trace_sync(&local, "Synced Trail data with Git remote `origin`.\n");

    assert_eq!(read_count(&trace, &project_tree), 0);
    let combined = chunk_id(&local, DATA, id);
    let (before_move, _) = trace.split_once("data.lock\n").expect("ref lock trace");
    // Validation and durability read the combined log before the ref moves;
    // confirmation opens it after. The cache doesn't reopen it.
    assert_eq!(read_count(before_move, &combined), 2);
    assert_eq!(
        [untouched, ours, theirs, combined].map(|chunk| read_count(&trace, &chunk)),
        [0, 1, 1, 3]
    );
    assert_cache_matches_rebuild(&local);
    let shown = local.json(&["task", "show", id]);
    assert_eq!(shown["priority"], "HIGH");
    assert_eq!(shown["title"], "From sync");
}

#[test]
fn a_current_show_reads_neither_the_task_directory_nor_its_log() {
    let (trail, _) = with_app();
    let task = app_task(&trail, "Selected");
    let key = task["key"].as_str().unwrap();
    let expected = trail.json(&["task", "show", key]);
    let tree = trail.git(&["rev-parse", "refs/trail/data:task"]);
    let _hidden = HiddenObject::by_id(&trail, &tree);

    let actual = trail.json(&["task", "show", key]);

    assert_eq!(actual, expected);
}

#[test]
fn text_task_list_does_not_decode_identity_rows() {
    let (trail, _) = with_app();
    let name = "Only in the actor row";
    trail.git(&["config", "user.name", name]);
    trail.git(&["config", "user.email", "actor@example.org"]);
    trail.git(&["config", "--unset", "trail.identity"]);
    let task = app_task(&trail, "One listed task");
    trail.ok(&["task", "show", task["key"].as_str().unwrap()]);
    let rows = trail.dir.join(".git/trail/cache/rows");
    let mut bytes = fs::read(&rows).unwrap();
    let offset = bytes
        .windows(name.len())
        .position(|bytes| bytes == name.as_bytes())
        .unwrap();
    bytes[offset] ^= 1;
    fs::write(rows, bytes).unwrap();
    let tree = trail.git(&["rev-parse", "refs/trail/data:task"]);
    let _hidden = HiddenObject::by_id(&trail, &tree);

    assert!(trail.ok(&["task", "list"]).contains("One listed task"));
}

#[test]
fn plain_list_skips_bodies_and_filtered_json_reads_only_retained_bodies() {
    let (trail, _) = with_app();
    let kept = app_task(&trail, "Kept task");
    trail.ok(&["project", "create", "OUT", "--name", "Other project"]);
    let discarded = "Discarded body text";
    trail.ok(&[
        "task",
        "create",
        "-p",
        "OUT",
        "-t",
        "Excluded task",
        "--desc",
        discarded,
    ]);
    trail.ok(&["task", "show", kept["key"].as_str().unwrap()]);
    let bodies = trail.dir.join(".git/trail/cache/bodies");
    let mut bytes = fs::read(&bodies).unwrap();
    let offset = bytes
        .windows(discarded.len())
        .position(|bytes| bytes == discarded.as_bytes())
        .unwrap();
    bytes[offset] ^= 1;
    fs::write(bodies, bytes).unwrap();
    let tree = trail.git(&["rev-parse", "refs/trail/data:task"]);
    let _hidden = HiddenObject::by_id(&trail, &tree);

    let plain = trail.ok(&["task", "list"]);
    assert!(plain.contains("Kept task") && plain.contains("Excluded task"));
    let included = trail.json(&["task", "list", "-p", "APP"]);
    assert_eq!(included.as_array().unwrap().len(), 1);
    assert_eq!(included[0]["id"], kept["id"]);
    let all = trail.run(&["-f", "json", "task", "list"]);
    assert_eq!(all.code, 1);
    assert!(all.stdout.is_empty());
    assert!(
        all.stderr.contains("Couldn't read Git tree"),
        "{}",
        all.stderr
    );
}

#[test]
fn history_reads_the_selected_git_log_but_not_an_unrelated_one() {
    let (trail, _) = with_app();
    let selected = app_task(&trail, "Selected");
    let other = app_task(&trail, "Unrelated");
    let key = selected["key"].as_str().unwrap();
    trail.ok(&["task", "show", key]);
    let expected = trail.json(&["task", "history", key]);
    let unrelated = HiddenObject::chunk(&trail, other["id"].as_str().unwrap());

    assert_eq!(trail.json(&["task", "history", key]), expected);

    drop(unrelated);
    let _selected = HiddenObject::chunk(&trail, selected["id"].as_str().unwrap());
    let refused = trail.run(&["task", "history", key]);
    assert_eq!(refused.code, 1);
    assert!(refused.stdout.is_empty());
    assert!(
        refused.stderr.contains("Couldn't read Git blob"),
        "{}",
        refused.stderr
    );
}

#[test]
fn the_first_show_after_a_write_does_not_replay_an_unchanged_log() {
    let (trail, _) = with_app();
    let task = app_task(&trail, "Selected");
    let key = task["key"].as_str().unwrap();
    let other = app_task(&trail, "Unchanged");
    assert_eq!(trail.json(&["task", "show", key])["title"], "Selected");
    let before = trail.git(&["rev-parse", DATA]);
    trail.ok(&["task", "update", key, "--title", "Changed"]);
    let after = trail.git(&["rev-parse", DATA]);
    assert_ne!(after, before);

    let root = trail.dir.join(".git/trail/cache/root");
    let pinned = fs::File::open(&root).unwrap();
    let hidden = HiddenObject::chunk(&trail, other["id"].as_str().unwrap());
    let shown = trail.json(&["task", "show", key]);
    drop(hidden);
    assert_eq!(shown["title"], "Changed");
    assert_eq!(
        fs::metadata(root).unwrap().ino(),
        pinned.metadata().unwrap().ino()
    );
    assert_cold_show_matches(&trail, key, &shown);
}

#[test]
fn an_incoming_sync_publishes_only_the_new_cache_root() {
    for merge in [false, true] {
        let (trail, _) = with_app();
        let upstream = bare_remote(&trail, "origin");
        let task = app_task(&trail, "Selected");
        let key = task["key"].as_str().unwrap();
        trail.ok(&["sync", "--push"]);
        assert_eq!(trail.json(&["task", "show", key])["title"], "Selected");
        let cache = trail.dir.join(".git/trail/cache");
        let index = cache.join("index");
        fs::write(&index, b"old lookup index").unwrap();
        let prior = fs::File::open(&index).unwrap();
        let root = cache.join("root");
        let peer = Trail::default();
        peer.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
        peer.ok(&["sync"]);
        if merge {
            trail.ok(&["task", "update", key, "--priority", "HIGH"]);
        }
        peer.ok(&["task", "update", key, "--title", "From sync"]);
        peer.ok(&["sync", "--push"]);
        let before_root = fs::read(&root).unwrap();
        let before = trail.git(&["rev-parse", DATA]);
        trail.ok(&["sync"]);
        assert_ne!(trail.git(&["rev-parse", DATA]), before);
        let parents = trail.git(&["rev-list", "--parents", "-n1", DATA]);
        assert_eq!(
            parents.split_whitespace().count(),
            if merge { 3 } else { 2 }
        );

        assert_same_index(&index, &prior, b"old lookup index");
        assert_ne!(fs::read(root).unwrap(), before_root);
        let shown = trail.json(&["task", "show", key]);

        assert_eq!(shown["title"], "From sync");
        assert_eq!(shown["priority"], if merge { "HIGH" } else { "MEDIUM" });
    }
}

#[test]
fn a_push_refreshes_a_cache_left_stale_by_an_external_write() {
    let (trail, _) = with_app();
    let upstream = bare_remote(&trail, "origin");
    let task = app_task(&trail, "Selected");
    let entity = task["id"].as_str().unwrap();
    let author = task["reporter"]["id"].as_str().unwrap();
    trail.ok(&["sync", "--push"]);
    let root = trail.dir.join(".git/trail/cache/root");
    let before = fs::read(&root).unwrap();
    append_records(
        || trail.backend(),
        &[set_field(
            EntityType::Task,
            entity.parse().unwrap(),
            author.parse().unwrap(),
            "title",
            "External edit",
            100,
        )],
    );

    let report = trail.json(&["sync", "--push"]);

    assert_eq!(report["pushed"], 1);
    assert_ne!(
        fs::read(root).unwrap(),
        before,
        "push didn't publish the refreshed cache"
    );
    let shown = trail.json(&["task", "show", entity]);
    assert_eq!(shown["title"], "External edit");
    let remote = Trail::default();
    remote.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    remote.ok(&["sync"]);
    assert_eq!(remote.json(&["task", "show", entity]), shown);
}

#[test]
fn sync_without_incoming_changes_leaves_the_lookup_index_alone() {
    let (trail, _) = with_app();
    bare_remote(&trail, "origin");
    let task = app_task(&trail, "Selected");
    let key = task["key"].as_str().unwrap();
    trail.ok(&["sync", "--push"]);
    trail.ok(&["task", "show", key]);
    let cache = trail.dir.join(".git/trail/cache");
    let index = cache.join("index");
    // A read no longer creates the legacy file, but a sync with nothing
    // to integrate must still leave one undisturbed.
    fs::write(&index, b"old lookup index").unwrap();
    let prior = fs::File::open(&index).unwrap();
    let saved = fs::read(&index).unwrap();

    let result = trail.json(&["sync"]);

    assert_eq!(result["integrated"], 0);
    assert_same_index(&index, &prior, &saved);

    trail.ok(&["task", "update", key, "--title", "Only local"]);
    let result = trail.json(&["sync", "--push"]);

    assert_eq!(result["integrated"], 0);
    assert_eq!(result["pushed"], 1);
    assert_same_index(&index, &prior, &saved);

    fs::remove_dir_all(&cache).unwrap();
    assert_eq!(trail.json(&["sync"])["integrated"], 0);
    assert!(!cache.exists());
}

#[test]
fn a_code_replacement_does_not_stop_sync_from_refreshing_the_cache() {
    let (seed, _) = with_app();
    let task = app_task(&seed, "Selected");
    let key = task["key"].as_str().unwrap();
    let trail = unjoined_peer(&seed);
    let before = trail.git(&["rev-parse", "HEAD"]);
    let tree = trail.git(&["rev-parse", "HEAD^{tree}"]);
    let replacement = trail.git(&["commit-tree", &tree, "-m", "Unrelated replacement"]);
    trail.git(&["replace", &before, &replacement]);
    let root = trail.dir.join(".git/trail/cache/root");

    let result = trail.json(&["sync"]);

    assert_eq!(result["joined"], true);
    let adopted = fs::File::open(&root).unwrap();

    seed.ok(&["task", "update", key, "--title", "From sync"]);
    seed.ok(&["sync", "--push"]);
    let result = trail.json(&["sync"]);

    assert_eq!(result["joined"], false);
    assert_eq!(result["integrated"], 1);
    assert_eq!(
        trail.git(&["rev-parse", DATA]),
        seed.git(&["rev-parse", DATA])
    );
    assert_ne!(
        root.metadata().unwrap().ino(),
        adopted.metadata().unwrap().ino()
    );
}

#[test]
fn sync_refreshes_the_cache_even_with_an_old_task_path_in_the_way() {
    let (seed, _) = with_app();
    app_task(&seed, "Selected");
    let trail = unjoined_peer(&seed);
    trail.ok(&["sync"]);
    let root = trail.dir.join(".git/trail/cache/root");
    let saved = fs::read(&root).unwrap();
    let before = trail.git(&["rev-parse", DATA]);
    seed.ok(&["project", "create", "NEW", "--name", "New project"]);
    seed.ok(&["task", "create", "-p", "NEW", "-t", "New task"]);
    seed.ok(&["sync", "--push"]);
    let old = trail.dir.join(".trail/tasks/NEW");
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    fs::write(&old, b"not a directory").unwrap();

    let report = trail.json(&["sync"]);

    assert_eq!(report["integrated"], 1);
    let after = trail.git(&["rev-parse", DATA]);
    assert_ne!(after, before);
    assert_eq!(after, seed.git(&["rev-parse", DATA]));
    assert_ne!(fs::read(root).unwrap(), saved);
    assert_eq!(fs::read(old).unwrap(), b"not a directory");
}

#[test]
fn a_delta_across_several_commits_recomputes_the_unchanged_tasks_labels_and_rules() {
    let (trail, project) = with_app();
    let parent = app_task(&trail, "Parent");
    let parent_key = parent["key"].as_str().unwrap();
    let parent_id = parent["id"].as_str().unwrap();
    let peer = trail.json(&[
        "task", "create", "-p", "APP", "-t", "Peer", "--parent", parent_key,
    ]);
    let peer_id = peer["id"].as_str().unwrap();
    let untouched = app_task(&trail, "Untouched");
    trail.ok(&["task", "complete", peer_id, "--resolution", "DONE"]);
    trail.ok(&["task", "complete", parent_id, "--resolution", "DONE"]);
    let before = trail.json(&["task", "show", parent_id]);
    assert_eq!(before["key"], parent_key);
    assert_eq!(before["reporter"]["name"], "Test User");
    assert_eq!(before["rule_conflicts"], serde_json::json!([]));

    let author: EntityId = parent["reporter"]["id"].as_str().unwrap().parse().unwrap();
    let changes = [
        (
            EntityType::Project,
            project["id"].as_str().unwrap().parse().unwrap(),
            "key",
            "NEW",
        ),
        (EntityType::Identity, author, "name", "Renamed"),
        (
            EntityType::Task,
            peer_id.parse().unwrap(),
            "status",
            "NOT STARTED",
        ),
    ];
    for (ty, entity, field, value) in changes {
        append_records(
            || trail.backend(),
            &[set_field(ty, entity, author, field, value, 100)],
        );
    }

    let shown = show_without_reopening(&trail, parent_id, untouched["id"].as_str().unwrap());
    assert!(shown["key"].as_str().unwrap().starts_with("NEW-"));
    assert_eq!(shown["reporter"]["name"], "Renamed");
    assert_eq!(shown["rule_conflicts"][0]["kind"], "open_subtask");
    let shown_peer = trail.json(&["task", "show", peer_id]);
    assert_eq!(shown_peer["status"], "NOT STARTED");
    assert_eq!(shown_peer["rule_conflicts"][0], shown["rule_conflicts"][0]);
}

fn set_field(
    ty: EntityType,
    entity: EntityId,
    author: EntityId,
    field: &str,
    value: &str,
    time: u64,
) -> Record {
    set_value(
        ty,
        entity,
        author,
        field,
        trail_jcs::Value::String(value.into()),
        time,
    )
}

fn set_value(
    ty: EntityType,
    entity: EntityId,
    author: EntityId,
    field: &str,
    value: trail_jcs::Value,
    time: u64,
) -> Record {
    let payload = trail_payload::encode_set_field(field.parse().unwrap(), value).unwrap();
    Operation::new(
        ty,
        OpKind::SetField,
        Subject::Change(entity),
        Origin::Command {
            nonce: Nonce::generate().unwrap(),
            author: Author::Identity(author),
        },
        OperationData {
            lamport: time.try_into().unwrap(),
            ts: 1_u64.try_into().unwrap(),
            resolves: Default::default(),
            payload,
        },
    )
    .unwrap()
    .encode()
    .unwrap()
}

fn set_task_title_outside_trail(trail: &Trail, task: &Value, title: &str) {
    append_records(
        || trail.backend(),
        &[set_field(
            EntityType::Task,
            task["id"].as_str().unwrap().parse().unwrap(),
            task["reporter"]["id"].as_str().unwrap().parse().unwrap(),
            "title",
            title,
            2,
        )],
    );
}

#[test]
fn a_missing_task_after_a_valid_delta_does_not_retry_an_uncached_read() {
    let (trail, project) = with_app();
    let task = app_task(&trail, "Selected");
    let key = task["key"].as_str().unwrap();
    trail.ok(&["task", "show", key]);
    set_task_title_outside_trail(&trail, &task, "Changed");
    let tip = trail.git(&["rev-parse", DATA]);
    let missing = "0".repeat(52);
    let args = ["task", "show", &missing];

    let hidden = HiddenObject::chunk(&trail, project["id"].as_str().unwrap());
    let refreshed = trail.run(&args);
    drop(hidden);
    fs::remove_dir_all(trail.dir.join(".git/trail/cache")).unwrap();
    let cold = trail.run(&args);

    assert_eq!(cold.code, 1);
    assert!(cold.stderr.contains(&missing), "{}", cold.stderr);
    assert_eq!(refreshed.code, cold.code);
    assert_eq!(refreshed.stdout, "");
    assert_eq!(refreshed.stderr, cold.stderr);
    assert_eq!(trail.git(&["rev-parse", DATA]), tip);
}

#[test]
fn a_new_task_can_reference_another_addition_in_the_same_delta() {
    let (trail, project) = with_app();
    let original = app_task(&trail, "Already present");
    trail.ok(&["task", "show", original["id"].as_str().unwrap()]);
    let cache = trail.dir.join(".git/trail/cache");
    let stale = trail.fixture.root().join("stale-cache");
    fs::rename(&cache, &stale).unwrap();
    trail.ok(&["project", "create", "NEW", "--name", "New"]);
    let mut tasks = ["First addition", "Second addition"]
        .map(|title| trail.json(&["task", "create", "-p", "NEW", "-t", title]));
    tasks.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    let first = tasks[0]["id"].as_str().unwrap();
    let second = tasks[1]["key"].as_str().unwrap();
    trail.ok(&["task", "update", first, "--related", second]);
    fs::remove_dir_all(&cache).unwrap();
    fs::rename(&stale, &cache).unwrap();

    let shown = show_without_reopening(&trail, first, project["id"].as_str().unwrap());
    assert_eq!(shown["project"], "NEW");
    assert_eq!(shown["related"], serde_json::json!([second]));
}

#[test]
fn an_unusable_cache_base_reads_the_current_tree_in_full() {
    #[derive(Debug)]
    enum Case {
        MissingTree,
        WrongMagic,
        WrongCompatibility,
    }
    for case in [
        Case::MissingTree,
        Case::WrongMagic,
        Case::WrongCompatibility,
    ] {
        let (trail, project) = with_app();
        let shown = app_task(&trail, "Original");
        let key = shown["key"].as_str().unwrap();
        trail.ok(&["task", "show", key]);
        let base = trail.git(&["rev-parse", "refs/trail/data^{tree}"]);
        set_task_title_outside_trail(&trail, &shown, "Changed");
        let tip = trail.git(&["rev-parse", DATA]);
        let root = trail.dir.join(".git/trail/cache/root");
        let mut bytes = fs::read(&root).unwrap();
        let hidden_base = match case {
            Case::MissingTree => Some(HiddenObject::by_id(&trail, &base)),
            Case::WrongMagic | Case::WrongCompatibility => {
                let compatibility = bytes.iter().position(|&byte| byte == b'\n').unwrap() + 1;
                let offset = if matches!(case, Case::WrongMagic) {
                    0
                } else {
                    compatibility
                };
                bytes[offset] ^= 1;
                fs::write(&root, &bytes).unwrap();
                None
            }
        };
        let hidden = HiddenObject::chunk(&trail, project["id"].as_str().unwrap());

        let run = trail.run(&["task", "show", key]);
        drop(hidden);
        drop(hidden_base);

        assert_eq!(run.code, 1, "{case:?}: {}", run.stdout);
        assert_eq!(run.stdout, "");
        assert!(
            run.stderr.contains("Couldn't read Git blob"),
            "{case:?}: {}",
            run.stderr
        );
        assert_eq!(
            fs::read(root).unwrap(),
            bytes,
            "{case:?}: published an unchecked cache"
        );
        assert_eq!(trail.json(&["task", "show", key])["title"], "Changed");
        assert_eq!(trail.git(&["rev-parse", DATA]), tip);
    }
}

#[test]
fn a_rewind_reuses_the_unchanged_rows() {
    let (trail, project) = with_app();
    let task = app_task(&trail, "Original");
    let key = task["key"].as_str().unwrap();
    let original = trail.git(&["rev-parse", DATA]);
    app_task(&trail, "Added");
    trail.ok(&["task", "show", key]);
    let current = trail.git(&["rev-parse", DATA]);
    trail.git(&["update-ref", DATA, &original, &current]);

    let shown = show_without_reopening(&trail, key, project["id"].as_str().unwrap());

    assert_eq!(shown["title"], "Original");
}

#[test]
fn an_overwritten_missing_reference_does_not_stop_a_delta_read() {
    let (trail, _) = with_app();
    let selected = app_task(&trail, "Selected");
    let other = app_task(&trail, "Other task");
    let key = selected["key"].as_str().unwrap();
    trail.ok(&["task", "show", key]);
    let entity = other["id"].as_str().unwrap().parse().unwrap();
    let author = other["reporter"]["id"].as_str().unwrap();
    let author_id = author.parse().unwrap();
    let missing = "0".repeat(52);
    let changed = [
        set_field(
            EntityType::Task,
            entity,
            author_id,
            "assignee",
            &missing,
            100,
        ),
        set_field(EntityType::Task, entity, author_id, "assignee", author, 101),
    ];
    append_records(|| trail.backend(), &changed);

    assert_eq!(
        trail.json(&["task", "show", key])["rule_conflicts"],
        serde_json::json!([])
    );
    let shown = trail.json(&["task", "show", other["key"].as_str().unwrap()]);
    assert_eq!(shown["assignee"]["id"], author);
    assert_eq!(shown["rule_conflicts"], serde_json::json!([]));
}

#[test]
fn removing_a_task_does_not_disturb_inactive_references_in_unchanged_logs() {
    let (trail, _) = with_app();
    let target = app_task(&trail, "Selected");
    let history = app_task(&trail, "Has history");
    let removed = app_task(&trail, "Will disappear");
    let key = target["key"].as_str().unwrap();
    let former = removed["id"].as_str().unwrap();
    let history_id = history["id"].as_str().unwrap();
    trail.ok(&["task", "update", history_id, "--related", former]);
    trail.ok(&["task", "update", history_id, "--related", ""]);
    assert_eq!(
        trail.json(&["task", "show", history_id])["related"],
        serde_json::json!([])
    );
    trail.ok(&["task", "show", key]);
    remove_from_tree(&trail, EntityType::Task, former);

    for key in [key, history_id] {
        assert_eq!(
            trail.json(&["task", "show", key])["rule_conflicts"],
            serde_json::json!([])
        );
    }
}

#[test]
fn missing_project_uses_full_ids_and_warns_in_a_cold_and_warm_show() {
    let (trail, project) = with_app();
    let task = app_task(&trail, "Selected");
    let id = task["id"].as_str().unwrap();
    let project = project["id"].as_str().unwrap();
    trail.ok(&["task", "show", id]);
    remove_from_tree(&trail, EntityType::Project, project);

    for _ in 0..2 {
        let shown = trail.json(&["task", "show", id]);
        assert_eq!(shown["key"], id);
        assert_eq!(shown["project"], project);
        assert_eq!(
            shown["rule_conflicts"],
            serde_json::json!([
                {"kind":"missing_reference", "task":id, "reference":"project", "target":project}
            ])
        );
    }
    let warning = format!("Task {id} has a missing project, {project}.");
    assert!(trail.ok(&["task", "show", id]).contains(&warning));
    let md = trail.ok(&["md", "show", id]);
    assert!(md.contains(&format!("# {warning}")), "{md}");
    assert!(md.contains(&format!("project: {project}\n")), "{md}");
}

#[test]
fn a_rule_conflict_prints_full_ids_without_key_quotes_when_the_project_is_missing() {
    let (trail, project) = with_app();
    let parent = app_task(&trail, "Parent");
    let parent_id = parent["id"].as_str().unwrap();
    let child = trail.json(&[
        "task", "create", "-p", "APP", "-t", "Child", "--parent", parent_id,
    ]);
    let child_id = child["id"].as_str().unwrap();
    append_records(
        || trail.backend(),
        &[set_field(
            EntityType::Task,
            parent_id.parse().unwrap(),
            parent["reporter"]["id"].as_str().unwrap().parse().unwrap(),
            "status",
            "COMPLETE",
            2,
        )],
    );
    remove_from_tree(&trail, EntityType::Project, project["id"].as_str().unwrap());

    let shown = trail.ok(&["task", "show", parent_id]);
    let warning = format!("Task {parent_id} is complete while subtask {child_id} is open.");
    assert!(shown.contains(&warning), "{shown}");
}

fn remove_from_tree(trail: &Trail, ty: EntityType, id: &str) {
    let tip = trail.git(&["rev-parse", DATA]);
    let path = entity_path(ty, id.parse().unwrap()).components().join("/");
    let index = trail.fixture.root().join("private-index");
    let edit_tree = |args: &[&str]| {
        let mut command = trail.fixture.command("git", &trail.dir);
        command.env("GIT_INDEX_FILE", &index).args(args);
        let run = Run::of(command);
        assert_eq!(run.code, 0, "git {args:?}: {}", run.stderr);
        run.stdout.trim().to_owned()
    };
    edit_tree(&["read-tree", &tip]);
    edit_tree(&["rm", "-rf", "--cached", "--", &path]);
    let tree = edit_tree(&["write-tree"]);
    let broken = trail.git(&[
        "commit-tree",
        &tree,
        "-p",
        &tip,
        "-m",
        "Remove fixture entity",
    ]);
    trail.git(&["update-ref", DATA, &broken, &tip]);
}

#[test]
fn an_invalid_delta_leaves_the_cache_unchanged_and_matches_the_full_rebuild_error() {
    let (trail, _) = with_app();
    let selected = app_task(&trail, "Selected");
    let mut others = ["One damaged log", "One newer log"].map(|title| app_task(&trail, title));
    others.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    let key = selected["key"].as_str().unwrap();
    let damaged = others[0]["id"].as_str().unwrap().parse().unwrap();
    let newer = others[1]["id"].as_str().unwrap().parse().unwrap();
    let author = selected["reporter"]["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    trail.ok(&["task", "show", key]);
    let bad = set_field(EntityType::Task, damaged, author, "unlisted", "x", 2);
    let operation = bad.id();
    append_records(|| trail.backend(), &[bad]);
    let nonce = Nonce::generate().unwrap();
    let unknown = format!(
        r#"{{"author":"{author}","entity":"{newer}","lamport":2,"nonce":"{nonce}","op":"teleport","payload":{{}},"source":"command","ts":1,"type":"task","v":1}}"#
    );
    append_unchecked_record(
        || trail.backend(),
        EntityType::Task,
        newer,
        unknown.as_bytes(),
    );

    // Refresh and rebuild both check the first changed log before moving on.
    assert_eq!(
        assert_same_git_error(&trail, key),
        format!(
            "Error: Trail data is damaged: the history of item {damaged} isn't valid\n\
             Caused by:\n1: Change {operation} has invalid data\n2: Unknown field `unlisted`\n"
        )
    );
}

#[test]
fn a_refreshed_show_ignores_old_markdown() {
    let (trail, _) = with_app();
    let selected = app_task(&trail, "Selected");
    let unrelated = app_task(&trail, "Unrelated");
    let key = selected["key"].as_str().unwrap();
    let other = unrelated["key"].as_str().unwrap();
    trail.ok(&["task", "show", key]);
    set_task_title_outside_trail(&trail, &selected, "Changed");
    let tip = trail.git(&["rev-parse", DATA]);
    let file = trail.dir.join(format!(".trail/tasks/APP/{other}.md"));
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let edited = b"Unrelated with an old unresolved edit";
    fs::write(&file, edited).unwrap();

    assert_eq!(trail.json(&["task", "show", key])["title"], "Changed");
    assert_eq!(trail.json(&["task", "show", other])["title"], "Unrelated");
    assert_eq!(trail.git(&["rev-parse", DATA]), tip);
    assert_eq!(fs::read(file).unwrap(), edited);
}

fn with_app() -> (Trail, Value) {
    let trail = Trail::initialized();
    let project = trail.json(&["project", "create", "APP", "--name", "App"]);
    (trail, project)
}

fn app_task(trail: &Trail, title: &str) -> Value {
    trail.json(&["task", "create", "-p", "APP", "-t", title])
}

fn assert_same_git_error(trail: &Trail, key: &str) -> String {
    let tip = trail.git(&["rev-parse", DATA]);
    let cache = trail.dir.join(".git/trail/cache");
    let root = cache.join("root");
    let old = fs::read(&root).unwrap();
    let warm = trail.run(&["task", "show", key]);
    assert_eq!(warm.code, 1, "{}", warm.stdout);
    assert_eq!(fs::read(root).unwrap(), old);
    fs::remove_dir_all(cache).unwrap();
    let cold = trail.run(&["task", "show", key]);
    assert_eq!(cold.code, 1);
    assert_eq!(cold.stdout, "");
    assert_eq!(warm.stdout, "");
    assert_eq!(warm.stderr, cold.stderr);
    assert_eq!(trail.git(&["rev-parse", DATA]), tip);
    cold.stderr
}

fn unjoined_peer(seed: &Trail) -> Trail {
    let remote = bare_remote(seed, "origin");
    seed.ok(&["sync", "--push"]);
    let peer = Trail::default();
    peer.git(&["remote", "add", "origin", remote.to_str().unwrap()]);
    peer
}

#[track_caller]
fn assert_same_index(path: &Path, prior: &fs::File, bytes: &[u8]) {
    assert_eq!(
        fs::metadata(path).unwrap().ino(),
        prior.metadata().unwrap().ino()
    );
    assert_eq!(fs::read(path).unwrap(), bytes);
}

pub(super) fn assert_cache_matches_rebuild(trail: &Trail) {
    let schema = Schema::format_1();
    let store = Store::open(trail.backend()).unwrap();
    let lock = store.lock(|_| {}).unwrap();
    let head = lock.head().unwrap();
    let actual = Cache::open(&head, &schema).expect("sync did not publish a current cache");
    // Rebuild replaces the stream files. The handles in `actual` still read the old files.
    let (_, cold) = Cache::rebuild(&lock, &schema, |warning| panic!("{warning}")).unwrap();
    assert_eq!(actual.tree(), cold.tree());
    for kind in EntityType::ALL {
        assert!(actual.ids(kind).eq(cold.ids(kind)), "{kind:?}");
    }
    let rows = |cache: &Cache<'_>| {
        EntityType::ALL
            .into_iter()
            .flat_map(|kind| cache.rows(kind).unwrap())
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };
    let actual_rows = rows(&actual);
    assert_eq!(actual_rows, rows(&cold));
    for row in actual_rows {
        assert_eq!(actual.body(row.id).unwrap(), cold.body(row.id).unwrap());
        for kind in std::iter::once(EdgeKind::Parent)
            .chain(schema.relation_types().iter().map(EdgeKind::Relation))
        {
            assert!(
                actual
                    .edges_in(row.id, kind)
                    .eq(cold.edges_in(row.id, kind)),
                "item {}",
                row.id
            );
        }
        if let RowData::Task(task) = row.data {
            for key in task.legacy_keys.into_iter().flatten() {
                let matches = |cache: &Cache<'_>| {
                    cache
                        .legacy_key(&key)
                        .collect::<Result<Vec<_>, _>>()
                        .unwrap()
                };
                assert_eq!(matches(&actual), matches(&cold), "{key}");
            }
        }
    }
}

fn assert_cold_show_matches(trail: &Trail, key: &str, shown: &Value) {
    let cache = trail.dir.join(".git/trail/cache");
    fs::remove_dir_all(&cache).unwrap();
    assert_eq!(&trail.json(&["task", "show", key]), shown);
    assert!(cache.join("root").exists());
}

fn show_without_reopening(trail: &Trail, key: &str, untouched: &str) -> Value {
    let tip = trail.git(&["rev-parse", DATA]);
    let root = trail.dir.join(".git/trail/cache/root");
    let before = fs::metadata(&root).unwrap().ino();
    // The chunk can only stop this read if it reopens a log with the same Git ID.
    let hidden = HiddenObject::chunk(trail, untouched);
    let run = trail.run(&["-f", "json", "task", "show", key]);
    drop(hidden);

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(run.stderr, "");
    let shown = serde_json::from_str::<Value>(&run.stdout).unwrap();
    let advanced = fs::metadata(&root).unwrap().ino();
    assert_ne!(advanced, before, "show did not publish the refreshed root");
    assert_eq!(trail.json(&["task", "show", key]), shown);
    assert_eq!(fs::metadata(&root).unwrap().ino(), advanced);
    assert_eq!(trail.git(&["rev-parse", DATA]), tip);
    fs::remove_dir_all(trail.dir.join(".git/trail/cache")).unwrap();
    assert_eq!(trail.json(&["task", "show", key]), shown);
    shown
}
