use std::path::{Path, PathBuf};

use serde_json::{Value, json};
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

fn publish(trail: &Trail) -> PathBuf {
    let remote = crate::sync::bare_remote(trail, "origin");
    trail.ok(&["sync", "--push"]);
    remote
}

fn connected(remote: &Path) -> Trail {
    let trail = Trail::default();
    trail.git(&["remote", "add", "origin", remote.to_str().unwrap()]);
    trail
}

fn join(remote: &Path) -> Trail {
    let trail = connected(remote);
    trail.ok(&["sync"]);
    trail
}

fn demote_concurrently(left: &Trail, remote: &Path, alpha: &str, beta: &str) -> Trail {
    let right = join(remote);
    left.ok(&["task", "move", alpha, "--parent", beta]);
    right.ok(&["task", "move", beta, "--parent", alpha]);
    left.ok(&["sync", "--push"]);
    right
}

fn assert_divergent(trail: &Trail, task: &str, cycle: &[&str]) {
    let shown = trail.json(&["task", "show", task]);
    assert_eq!(shown["key"], task);
    assert!(shown.get("project").is_none());
    assert_eq!(shown["kind"], "SUBTASK");
    assert_eq!(
        shown["divergent"],
        json!({"kind": "parent_cycle", "tasks": cycle})
    );
    assert_eq!(shown["rule_conflicts"], json!([]));
}

#[test]
fn a_parent_cycle_is_shown_separately_from_rule_conflicts_until_a_move_breaks_it() {
    let left = projects();
    let alpha = create(&left, "Alpha", &[]);
    let beta = create(&left, "Beta", &[]);
    let child = create(&left, "Child", &["--parent", id(&alpha)]);
    let remote = publish(&left);
    let right = demote_concurrently(&left, &remote, id(&alpha), id(&beta));
    let sync = right.run(&["sync"]);
    assert_eq!(sync.code, 0, "{}", sync.stderr);
    let unrelated = create(&right, "Unrelated", &[]);
    let mut cycle = [id(&alpha), id(&beta)];
    cycle.sort_unstable();
    let [first, second] = cycle;
    let explanation =
        format!("This task has no project: its parents form a cycle through {first} and {second}.");
    let list = right.ok(&["task", "list"]);
    let export = right.fixture.root().join("export");
    right.ok(&["md", "export", export.to_str().unwrap()]);

    for task in [&alpha, &beta, &child] {
        let task = id(task);
        assert_divergent(&right, task, &cycle);
        let shown = right.ok(&["task", "show", task]);
        assert!(shown.contains(&format!("\nDivergent:\n  {explanation}\n  Hint: Move one of them to a project, for example `trail task move {first} --project <key>`.\n")), "{shown}");
        assert!(
            list.lines()
                .any(|line| line.contains(task) && line.ends_with("(divergent)")),
            "{list}"
        );
        let markdown = right.ok(&["md", "show", task]);
        assert!(!markdown.contains("\nproject:"), "{markdown}");
        assert!(markdown.contains(&format!("\n# Divergent (generated):\n# {explanation}\n# To end it, change `parent` to a top-level task, or remove `parent` and add a `project` line.\n")), "{markdown}");
        assert_eq!(
            std::fs::read_to_string(export.join(format!("{task}.md"))).unwrap(),
            markdown
        );
    }
    assert_eq!(list.matches("(divergent)").count(), 3);
    let shown = right.json(&["task", "show", id(&unrelated)]);
    assert!(shown.get("divergent").is_none());
    let filtered = right.run(&["-f", "json", "task", "list", "-p", "APP"]);
    assert_eq!(filtered.code, 0, "{}", filtered.stderr);
    let rows: Value = serde_json::from_str(&filtered.stdout).unwrap();
    assert_eq!(rows, json!([unrelated]));
    assert_eq!(
        filtered.stderr,
        "Warning: 3 tasks have no project because their parents form a cycle.\nHint: Run `trail task list` to see them.\n"
    );
    assert_cache_matches_rebuild(&right);

    right.ok(&["task", "move", id(&alpha), "--project", "WEB"]);
    for task in [&alpha, &beta, &child] {
        let shown = right.json(&["task", "show", id(task)]);
        assert!(shown.get("divergent").is_none());
        assert_eq!(shown["project"], "WEB");
    }
    let child = right.json(&["task", "show", id(&child)]);
    assert_eq!(child["rule_conflicts"][0]["kind"], "nested_subtask");
    assert_cache_matches_rebuild(&right);
}

#[test]
fn sync_warns_once_about_newly_divergent_tasks_without_changing_its_json() {
    let left = projects();
    let alpha = create(&left, "Alpha", &[]);
    let beta = create(&left, "Beta", &[]);
    create(&left, "Descendant", &["--parent", id(&alpha)]);
    let remote = publish(&left);
    let right = demote_concurrently(&left, &remote, id(&alpha), id(&beta));

    let run = right.run(&["-f", "json", "sync"]);
    let warning = "Warning: This sync left 3 tasks without a project: their parents form a cycle.\nHint: Run `trail task list` to see them.\n";
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(run.stderr, warning);
    assert_eq!(
        serde_json::from_str::<Value>(&run.stdout).unwrap(),
        json!({"fetched": ["origin"], "integrated": 1, "joined": false, "pushed": 0})
    );
    assert_eq!(
        right.json(&["sync", "--push"]),
        json!({"fetched": ["origin"], "integrated": 0, "joined": false, "pushed": 1, "pushed_to": "origin"})
    );
    right.ok(&["sync"]);

    for trail in [&connected(&remote), &left] {
        let run = trail.run(&["sync"]);
        assert_eq!(run.code, 0, "{}", run.stderr);
        assert_eq!(run.stderr, warning);
    }

    left.ok(&["task", "update", id(&alpha), "--title", "Revised title"]);
    left.ok(&["sync", "--push"]);
    std::fs::remove_dir_all(right.dir.join(".git/trail/cache")).unwrap();
    assert_eq!(right.json(&["sync"])["integrated"], 1);
    assert_eq!(
        right.json(&["task", "show", id(&alpha)])["title"],
        "Revised title"
    );
}
