use serde_json::Value;
use trail_layout::entity_path;
use trail_op::EntityType;

use crate::{Trail, cache_refresh::assert_cache_matches_rebuild};

const DATA: &str = "refs/trail/data";

fn projects() -> Trail {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "Application"]);
    trail.ok(&["project", "create", "WEB", "--name", "Website"]);
    trail
}

fn create(trail: &Trail, title: &str, extra: &[&str]) -> Value {
    let mut args = vec!["task", "create", "-p", "APP", "-t", title];
    args.extend_from_slice(extra);
    trail.json(&args)
}

fn id(task: &Value) -> &str {
    task["id"].as_str().unwrap()
}

fn task_log(trail: &Trail, task: &Value) -> String {
    let path = entity_path(EntityType::Task, id(task).parse().unwrap())
        .components()
        .join("/");
    trail.git(&["rev-parse", &format!("{DATA}:{path}")])
}

#[test]
fn moving_to_a_project_changes_the_task_key_without_changing_its_id() {
    let trail = projects();
    let task = create(&trail, "Fix import", &[]);
    let id = id(&task);
    let moved = trail.json(&["task", "move", id, "--project", "WEB"]);

    let key = moved["key"].as_str().unwrap();
    assert!(key.starts_with("WEB-"), "{key}");
    assert_eq!(moved["id"], id);
    assert_eq!(moved["project"], "WEB");
    assert_eq!(trail.json(&["task", "show", key])["id"], id);
    assert_eq!(trail.json(&["task", "show", &id[..4]])["id"], id);
}

#[test]
fn a_child_follows_a_parent_to_its_new_project_without_a_write() {
    let trail = projects();
    let parent = create(&trail, "Parent", &[]);
    let child = create(&trail, "Child", &["--parent", id(&parent)]);
    let original_log = task_log(&trail, &child);

    trail.ok(&["task", "move", id(&parent), "--project", "WEB"]);

    let shown = trail.json(&["task", "show", id(&child)]);
    let key = shown["key"].as_str().unwrap();
    assert!(key.starts_with("WEB-"), "{key}");
    assert_eq!(shown["project"], "WEB");
    assert_eq!(shown["kind"], "SUBTASK");
    assert_eq!(trail.json(&["task", "show", key])["id"], id(&child));
    assert_eq!(
        trail
            .json(&["task", "list", "-p", "WEB"])
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        trail.json(&["task", "list", "-p", "APP"]),
        serde_json::json!([])
    );
    assert_eq!(task_log(&trail, &child), original_log);
    assert_cache_matches_rebuild(&trail);
}

#[test]
fn demotion_carries_subtasks_in_one_commit_and_promotion_reveals_the_stored_kind() {
    let trail = projects();
    let bug = create(&trail, "Bug", &["--kind", "BUG"]);
    let parent = create(&trail, "Destination", &[]);
    let child = create(&trail, "Child", &["--parent", id(&bug)]);
    let tip = trail.git(&["rev-parse", DATA]);

    let demoted = trail.json(&["task", "move", id(&bug), "--parent", id(&parent)]);

    let parent_key = parent["key"].as_str().unwrap();
    assert_eq!(demoted["kind"], "SUBTASK");
    assert_eq!(demoted["parent"], parent_key);
    assert_eq!(
        trail.json(&["task", "show", id(&child)])["parent"],
        parent_key
    );
    assert_eq!(trail.git(&["rev-parse", &format!("{DATA}^")]), tip);
    assert_cache_matches_rebuild(&trail);

    let promoted = trail.json(&["task", "move", id(&bug), "--project", "WEB"]);
    assert_eq!(promoted["kind"], "BUG");
    assert!(promoted.get("parent").is_none());
    assert_eq!(trail.json(&["task", "show", id(&child)])["project"], "APP");
}

#[test]
fn a_move_requires_one_destination_and_refuses_a_bad_parent_without_committing() {
    let trail = projects();
    let top = create(&trail, "Parent", &[]);
    let child = create(&trail, "Child", &["--parent", id(&top)]);
    let moved = create(&trail, "Moved", &[]);
    let closed = create(&trail, "Closed", &[]);
    trail.ok(&["task", "complete", id(&closed), "--resolution", "DONE"]);
    let tip = trail.git(&["rev-parse", DATA]);
    for extra in [vec![], vec!["--project", "WEB", "--parent", id(&top)]] {
        let mut args = vec!["task", "move", id(&moved)];
        args.extend(extra);
        let refused = trail.run(&args);
        assert_eq!(refused.code, 2, "{}", refused.stderr);
        assert!(refused.stdout.is_empty());
    }
    for (parent, message) in [
        (&moved, "under itself"),
        (&child, "itself a subtask"),
        (&closed, "is complete"),
    ] {
        let refused = trail.run(&["task", "move", id(&moved), "--parent", id(parent)]);
        assert_eq!(refused.code, 1, "{}", refused.stderr);
        assert!(refused.stdout.is_empty());
        assert!(refused.stderr.contains(message), "{}", refused.stderr);
    }
    assert_eq!(trail.git(&["rev-parse", DATA]), tip);
}
