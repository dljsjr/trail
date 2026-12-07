use std::{fs, os::unix::fs::MetadataExt, path::PathBuf};

use serde_json::Value;
use trail_id::EntityId;
use trail_nonce::Nonce;
use trail_op::{Author, EntityType, OpKind, Operation, OperationData, Origin, Record, Subject};
use trail_testkit::append_records;

use crate::{Trail, sync::bare_remote};

const DATA: &str = "refs/trail/data";

struct HiddenChunk {
    object: PathBuf,
    hidden: PathBuf,
}

impl HiddenChunk {
    fn new(trail: &Trail, entity: &str) -> Self {
        let needle = format!("/{entity}/");
        let entries = trail.git(&["ls-tree", "-r", "--format=%(objectname)%x09%(path)", DATA]);
        let chunks: Vec<_> = entries
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .filter(|(_, path)| path.contains(&needle))
            .map(|(id, _)| id)
            .collect();
        let [id] = chunks.as_slice() else {
            panic!("expected a single log part for {entity}: {chunks:?}");
        };
        let path = format!("objects/{}/{}", &id[..2], &id[2..]);
        let object =
            PathBuf::from(trail.git(&["rev-parse", "--path-format=absolute", "--git-path", &path]));
        let hidden = trail.fixture.root().join("hidden-chunk");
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
        assert!(!accessible, "Git has another copy of chunk {id}");
        chunk
    }
}

impl Drop for HiddenChunk {
    fn drop(&mut self) {
        fs::rename(&self.hidden, &self.object).unwrap();
    }
}

#[test]
fn the_first_show_after_a_write_does_not_replay_an_unchanged_log() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let task = trail.json(&["task", "create", "-p", "APP", "-t", "Selected"]);
    let key = task["key"].as_str().unwrap();
    let other = trail.json(&["task", "create", "-p", "APP", "-t", "Unchanged"]);
    assert_eq!(trail.json(&["task", "show", key])["title"], "Selected");
    let before = trail.git(&["rev-parse", DATA]);
    trail.ok(&["task", "update", key, "--title", "Changed"]);
    let after = trail.git(&["rev-parse", DATA]);
    assert_ne!(after, before);

    let shown = show_without_reopening(&trail, key, other["id"].as_str().unwrap());
    assert_eq!(shown["title"], "Changed");
}

#[test]
fn the_first_show_after_sync_does_not_replay_an_unchanged_project() {
    for merge in [false, true] {
        let trail = Trail::initialized();
        let upstream = bare_remote(&trail, "origin");
        let project = trail.json(&["project", "create", "APP", "--name", "App"]);
        let task = trail.json(&["task", "create", "-p", "APP", "-t", "Selected"]);
        let key = task["key"].as_str().unwrap();
        trail.ok(&["sync", "--push"]);
        assert_eq!(trail.json(&["task", "show", key])["title"], "Selected");
        let peer = Trail::default();
        peer.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
        peer.ok(&["sync"]);
        if merge {
            trail.ok(&["task", "update", key, "--priority", "HIGH"]);
        }
        peer.ok(&["task", "update", key, "--title", "From sync"]);
        peer.ok(&["sync", "--push"]);
        let before = trail.git(&["rev-parse", DATA]);
        trail.ok(&["sync"]);
        assert_ne!(trail.git(&["rev-parse", DATA]), before);
        let parents = trail.git(&["rev-list", "--parents", "-n1", DATA]);
        assert_eq!(
            parents.split_whitespace().count(),
            if merge { 3 } else { 2 }
        );

        let shown = show_without_reopening(&trail, key, project["id"].as_str().unwrap());
        assert_eq!(shown["title"], "From sync");
        assert_eq!(shown["priority"], if merge { "HIGH" } else { "MEDIUM" });
    }
}

#[test]
fn a_delta_across_several_commits_recomputes_the_unchanged_tasks_labels_and_rules() {
    let trail = Trail::initialized();
    let project = trail.json(&["project", "create", "APP", "--name", "App"]);
    let parent = trail.json(&["task", "create", "-p", "APP", "-t", "Parent"]);
    let parent_key = parent["key"].as_str().unwrap();
    let parent_id = parent["id"].as_str().unwrap();
    let peer = trail.json(&[
        "task", "create", "-p", "APP", "-t", "Peer", "--parent", parent_key,
    ]);
    let peer_id = peer["id"].as_str().unwrap();
    let untouched = trail.json(&["task", "create", "-p", "APP", "-t", "Untouched"]);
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
            &[set_field(ty, entity, author, field, value)],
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
) -> Record {
    let payload = trail_payload::encode_set_field(
        field.parse().unwrap(),
        trail_jcs::Value::String(value.into()),
    )
    .unwrap();
    Operation::new(
        ty,
        OpKind::SetField,
        Subject::Change(entity),
        Origin::Command {
            nonce: Nonce::generate().unwrap(),
            author: Author::Identity(author),
        },
        OperationData {
            lamport: 100_u64.try_into().unwrap(),
            ts: 1_u64.try_into().unwrap(),
            resolves: Default::default(),
            payload,
        },
    )
    .unwrap()
    .encode()
    .unwrap()
}

#[test]
fn a_missing_task_after_a_valid_delta_does_not_retry_an_uncached_read() {
    let trail = Trail::initialized();
    let project = trail.json(&["project", "create", "APP", "--name", "App"]);
    let task = trail.json(&["task", "create", "-p", "APP", "-t", "Selected"]);
    let key = task["key"].as_str().unwrap();
    trail.ok(&["task", "show", key]);
    trail.ok(&["task", "update", key, "--title", "Changed"]);
    let tip = trail.git(&["rev-parse", DATA]);
    let missing = "0".repeat(52);
    let args = ["task", "show", &missing];

    let hidden = HiddenChunk::new(&trail, project["id"].as_str().unwrap());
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
    let trail = Trail::initialized();
    let project = trail.json(&["project", "create", "APP", "--name", "App"]);
    let original = trail.json(&["task", "create", "-p", "APP", "-t", "Already present"]);
    trail.ok(&["task", "show", original["id"].as_str().unwrap()]);
    trail.ok(&["project", "create", "NEW", "--name", "New"]);
    let mut tasks = ["First addition", "Second addition"]
        .map(|title| trail.json(&["task", "create", "-p", "NEW", "-t", title]));
    tasks.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    let first = tasks[0]["id"].as_str().unwrap();
    let second = tasks[1]["key"].as_str().unwrap();
    trail.ok(&["task", "update", first, "--related", second]);

    let shown = show_without_reopening(&trail, first, project["id"].as_str().unwrap());
    assert_eq!(shown["project"], "NEW");
    assert_eq!(shown["related"], serde_json::json!([second]));
}

fn show_without_reopening(trail: &Trail, key: &str, untouched: &str) -> Value {
    let tip = trail.git(&["rev-parse", DATA]);
    let index = trail.dir.join(".git/trail/cache/index");
    let before = fs::metadata(&index).unwrap().ino();
    // The chunk can only stop this read if it reopens a log with the same Git ID.
    let hidden = HiddenChunk::new(trail, untouched);
    let run = trail.run(&["-f", "json", "task", "show", key]);
    drop(hidden);

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(run.stderr, "");
    let shown = serde_json::from_str::<Value>(&run.stdout).unwrap();
    let advanced = fs::metadata(&index).unwrap().ino();
    assert_ne!(advanced, before, "show did not publish the refreshed index");
    assert_eq!(trail.json(&["task", "show", key]), shown);
    assert_eq!(fs::metadata(&index).unwrap().ino(), advanced);
    assert_eq!(trail.git(&["rev-parse", DATA]), tip);
    fs::remove_dir_all(trail.dir.join(".git/trail/cache")).unwrap();
    assert_eq!(trail.json(&["task", "show", key]), shown);
    shown
}
