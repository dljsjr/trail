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
    let warning = "Warning: 3 tasks have no project because their parents form a cycle.\nHint: Run `trail task list` to see them.\n";
    assert_eq!(filtered.stderr, warning);
    let text = right.run(&["task", "list", "-p", "APP"]);
    assert_eq!(text.code, 0, "{}", text.stderr);
    assert_eq!(text.stderr, warning);
    assert!(text.stdout.contains("Unrelated"), "{}", text.stdout);
    assert!(!text.stdout.contains("(divergent)"), "{}", text.stdout);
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

#[test]
fn concurrent_creates_and_moves_leave_children_with_their_final_parents() {
    let left = projects();
    let alpha = create(&left, "Old parent", &[]);
    let beta = create(&left, "New parent", &[]);
    let stayed = create(&left, "Stayed", &["--parent", id(&alpha)]);
    let reparented = create(&left, "Reparented", &["--parent", id(&alpha)]);
    let promoted = create(&left, "Promoted", &["--parent", id(&alpha)]);
    let stayed_log = task_log(&left, &stayed);
    let remote = publish(&left);
    let right = join(&remote);
    for parent in [&alpha, &beta] {
        left.ok(&["task", "move", id(parent), "--project", "WEB"]);
    }
    let added = create(&right, "New child", &["--parent", id(&alpha)]);
    right.ok(&["task", "move", id(&reparented), "--parent", id(&beta)]);
    right.ok(&["task", "move", id(&promoted), "--project", "APP"]);
    left.ok(&["sync", "--push"]);

    right.ok(&["sync"]);

    let web = right.json(&["task", "list", "-p", "WEB"]);
    for (child, parent) in [(&stayed, &alpha), (&added, &alpha), (&reparented, &beta)] {
        let shown = right.json(&["task", "show", id(child)]);
        let shown_parent = right.json(&["task", "show", id(parent)]);
        assert_eq!(shown["parent"], shown_parent["key"]);
        assert_eq!(shown["project"], "WEB");
        assert_eq!(shown["kind"], "SUBTASK");
        assert_eq!(shown["conflicts"], json!([]));
        assert_eq!(shown["rule_conflicts"], json!([]));
        assert!(
            web.as_array()
                .unwrap()
                .iter()
                .any(|task| task["id"] == shown["id"])
        );
    }
    assert_eq!(task_log(&right, &stayed), stayed_log);
    let app = right.json(&["task", "list", "-p", "APP"]);
    assert_eq!(app.as_array().unwrap().len(), 1);
    assert_eq!(app[0]["id"], promoted["id"]);
    let promoted = right.json(&["task", "show", id(&promoted)]);
    assert_eq!(promoted["project"], "APP");
    assert_eq!(promoted["kind"], "TASK");
    assert!(promoted.get("parent").is_none());
    assert_eq!(promoted["conflicts"], json!([]));
    assert_eq!(promoted["rule_conflicts"], json!([]));
    assert_cache_matches_rebuild(&right);
}

#[test]
fn completing_a_parent_concurrently_with_adding_open_subtasks_reports_each_edge() {
    let left = projects();
    let parent = create(&left, "Parent", &[]);
    let moved = create(&left, "Open task to move", &[]);
    let remote = publish(&left);
    let right = join(&remote);
    left.ok(&["task", "complete", id(&parent), "--resolution", "DONE"]);
    right.ok(&["task", "move", id(&moved), "--parent", id(&parent)]);
    let created = create(&right, "New open child", &["--parent", id(&parent)]);
    left.ok(&["sync", "--push"]);

    right.ok(&["sync"]);

    let shown_parent = right.json(&["task", "show", id(&parent)]);
    assert_eq!(shown_parent["status"], "COMPLETE");
    assert_eq!(shown_parent["conflicts"], json!([]));
    assert!(shown_parent.get("divergent").is_none());
    let rules = shown_parent["rule_conflicts"].as_array().unwrap();
    assert_eq!(rules.len(), 2);
    for child in [&created, &moved] {
        let shown = right.json(&["task", "show", id(child)]);
        let expected =
            json!({"kind": "open_subtask", "parent": shown_parent["key"], "subtask": shown["key"]});
        assert_eq!(shown["status"], "NOT STARTED");
        assert_eq!(shown["conflicts"], json!([]));
        assert_eq!(shown["rule_conflicts"], json!([expected]));
        assert!(shown.get("divergent").is_none());
        assert!(rules.contains(&expected), "{rules:?}");
    }
    assert_cache_matches_rebuild(&right);
}

#[test]
fn a_concurrently_nested_subtask_keeps_its_project_and_reports_the_rule_on_both_ends() {
    let left = projects();
    let parent = create(&left, "Parent", &[]);
    let outer = left.json(&["task", "create", "-p", "WEB", "-t", "Outer"]);
    let remote = publish(&left);
    let right = join(&remote);
    left.ok(&["task", "move", id(&parent), "--parent", id(&outer)]);
    let child = create(&right, "Child", &["--parent", id(&parent)]);
    left.ok(&["sync", "--push"]);

    right.ok(&["sync"]);

    let parent = right.json(&["task", "show", id(&parent)]);
    let child = right.json(&["task", "show", id(&child)]);
    let rule =
        json!([{"kind": "nested_subtask", "parent": parent["key"], "subtask": child["key"]}]);
    for task in [&parent, &child] {
        assert_eq!(task["project"], "WEB");
        assert_eq!(task["rule_conflicts"], rule);
        assert!(task.get("divergent").is_none());
    }
    assert_eq!(child["parent"], parent["key"]);
    assert_cache_matches_rebuild(&right);
}

#[test]
fn three_clones_can_close_a_cycle_and_one_move_breaks_it_for_the_descendant_too() {
    let left = projects();
    let alpha = create(&left, "Alpha", &[]);
    let beta = create(&left, "Beta", &[]);
    let gamma = create(&left, "Gamma", &[]);
    let remote = publish(&left);
    let middle = join(&remote);
    let right = join(&remote);
    left.ok(&["task", "move", id(&alpha), "--parent", id(&beta)]);
    middle.ok(&["task", "move", id(&beta), "--parent", id(&gamma)]);
    right.ok(&["task", "move", id(&gamma), "--parent", id(&alpha)]);
    let child = create(&right, "Descendant", &["--parent", id(&alpha)]);
    left.ok(&["sync", "--push"]);
    middle.ok(&["sync", "--push"]);

    let run = right.run(&["sync"]);

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(
        run.stderr,
        "Warning: This sync left 4 tasks without a project: their parents form a cycle.\nHint: Run `trail task list` to see them.\n"
    );
    let mut ids = [id(&alpha), id(&beta), id(&gamma)];
    ids.sort_unstable();
    let [a, b, c] = ids;
    let explanation =
        format!("This task has no project: its parents form a cycle through {a}, {b}, and {c}.");
    let tasks = [&alpha, &beta, &gamma, &child];
    let list = right.ok(&["task", "list"]);
    for task in tasks.map(id) {
        assert_divergent(&right, task, &ids);
        let shown = right.ok(&["task", "show", task]);
        assert!(
            shown.contains(&format!("\nDivergent:\n  {explanation}\n")),
            "{shown}"
        );
        let markdown = right.ok(&["md", "show", task]);
        assert!(
            markdown.contains(&format!("\n# Divergent (generated):\n# {explanation}\n")),
            "{markdown}"
        );
        assert!(!markdown.contains("\nproject:"), "{markdown}");
        assert!(
            list.lines()
                .any(|line| line.contains(task) && line.ends_with("(divergent)")),
            "{list}"
        );
    }
    assert_cache_matches_rebuild(&right);

    right.ok(&["task", "move", id(&alpha), "--project", "WEB"]);
    for task in tasks.map(id) {
        let shown = right.json(&["task", "show", task]);
        assert_eq!(shown["project"], "WEB");
        assert!(shown.get("divergent").is_none());
    }
}

#[test]
fn when_two_moves_conflict_on_a_parent_the_unchanged_child_follows_the_shown_project() {
    let left = projects();
    left.ok(&["project", "create", "OPS", "--name", "Operations"]);
    let parent = create(&left, "Parent", &[]);
    let child = create(&left, "Child", &["--parent", id(&parent)]);
    let child_log = task_log(&left, &child);
    let remote = publish(&left);
    let right = join(&remote);
    left.ok(&["task", "move", id(&parent), "--project", "WEB"]);
    right.ok(&["task", "move", id(&parent), "--project", "OPS"]);
    left.ok(&["sync", "--push"]);

    right.ok(&["sync"]);

    let parent = right.json(&["task", "show", id(&parent)]);
    let conflicts = parent["conflicts"].as_array().unwrap();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0]["part"], "parent");
    let sides = conflicts[0]["sides"].as_array().unwrap();
    assert_eq!(sides.len(), 2);
    for project in ["WEB", "OPS"] {
        assert!(sides.contains(&json!({"value": {"project": project}})));
    }
    let project = parent["project"].as_str().unwrap();
    assert!(["WEB", "OPS"].contains(&project));
    let shown = right.json(&["task", "show", id(&child)]);
    assert_eq!(shown["project"], project);
    assert_eq!(shown["parent"], parent["key"]);
    assert_eq!(shown["conflicts"], json!([]));
    assert_eq!(shown["rule_conflicts"], json!([]));
    let markdown = right.ok(&["md", "show", id(&child)]);
    assert!(
        markdown.contains(&format!("\nproject: {project}\n")),
        "{markdown}"
    );
    let listed = right.json(&["task", "list", "-p", project]);
    assert!(
        listed
            .as_array()
            .unwrap()
            .iter()
            .any(|task| task["id"] == child["id"])
    );
    assert_eq!(task_log(&right, &child), child_log);
    assert_cache_matches_rebuild(&right);
}

#[test]
fn concurrent_reparents_show_one_parent_and_an_explicit_move_resolves_the_conflict() {
    let left = projects();
    let original = create(&left, "Original parent", &[]);
    let alpha = create(&left, "Alpha", &[]);
    let beta = create(&left, "Beta", &[]);
    let child = create(&left, "Child", &["--parent", id(&original)]);
    let remote = publish(&left);
    let right = join(&remote);
    left.ok(&["task", "move", id(&child), "--parent", id(&alpha)]);
    right.ok(&["task", "move", id(&child), "--parent", id(&beta)]);
    left.ok(&["sync", "--push"]);
    right.ok(&["sync"]);

    let shown = right.json(&["task", "show", id(&child)]);
    let selected = shown["parent"].as_str().unwrap();
    let conflicts = shown["conflicts"].as_array().unwrap();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0]["part"], "parent");
    let sides = conflicts[0]["sides"].as_array().unwrap();
    assert_eq!(sides.len(), 2);
    let mut listings = 0;
    for parent in [&alpha, &beta] {
        let key = right.json(&["task", "show", id(parent)])["key"].clone();
        assert!(sides.contains(&json!({"value": {"parent": key}})));
        let rows = right.json(&["task", "list", "--parent", id(parent)]);
        let rows = rows.as_array().unwrap();
        if key == selected {
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0]["id"], child["id"]);
        } else {
            assert!(rows.is_empty());
        }
        listings += rows.len();
    }
    assert_eq!(listings, 1);

    right.ok(&["task", "move", id(&child), "--parent", selected]);

    let resolved = right.json(&["task", "show", id(&child)]);
    assert_eq!(resolved["parent"], selected);
    assert_eq!(resolved["conflicts"], json!([]));
    let history = right.json(&["task", "history", id(&child)]);
    let last = history.as_array().unwrap().last().unwrap();
    assert_eq!(last["op"], "move");
    assert_eq!(last["source"], "command");
    assert_eq!(last["set"], json!({"parent": selected}));
    assert_eq!(last["resolves"], conflicts[0]["ids"]);
    assert_cache_matches_rebuild(&right);
}

#[test]
fn replacing_a_parent_block_with_the_shown_side_records_one_resolving_move() {
    let left = projects();
    let original = create(&left, "Original parent", &[]);
    let other = create(&left, "Other parent", &[]);
    let child = create(&left, "Child", &["--parent", id(&original)]);
    let child = id(&child);
    let remote = publish(&left);
    let right = join(&remote);
    left.ok(&["task", "move", child, "--parent", id(&other)]);
    right.ok(&["task", "move", child, "--project", "WEB"]);
    left.ok(&["sync", "--push"]);
    right.ok(&["sync"]);
    let shown = right.json(&["task", "show", child]);
    let conflicts = shown["conflicts"].as_array().unwrap();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0]["part"], "parent");
    let parent_key = right.json(&["task", "show", id(&other)])["key"].clone();
    let sides = conflicts[0]["sides"].as_array().unwrap();
    assert_eq!(sides.len(), 2);
    assert!(sides.contains(&json!({"value": {"project": "WEB"}})));
    assert!(sides.contains(&json!({"value": {"parent": parent_key}})));
    let (chosen, expected_set, kind, project) = if let Some(parent) = shown["parent"].as_str() {
        assert_eq!(parent, parent_key);
        (
            format!("parent: {parent}\n"),
            json!({"parent": parent}),
            "SUBTASK",
            "APP",
        )
    } else {
        (
            "project: WEB\n".into(),
            json!({"project": "WEB"}),
            "TASK",
            "WEB",
        )
    };
    let history = right.json(&["task", "history", child]);
    let markdown = right.ok(&["md", "show", child]);
    let (before, block) = markdown
        .split_once("<<<<<<< conflict parent: side 1 of 2\n")
        .unwrap();
    let (block, after) = block
        .split_once(">>>>>>> conflict parent: side 2 of 2\n")
        .unwrap();
    assert!(
        block.lines().any(|line| line == chosen.trim_end()),
        "{block}"
    );
    for outside in [before, after] {
        assert!(
            !outside
                .lines()
                .any(|line| line.starts_with("project:") || line.starts_with("parent:")),
            "{outside}"
        );
    }
    let edited = format!("{before}{chosen}{after}");

    let saved = crate::task_files::edit_to(&right, child, &edited);

    assert_eq!(saved.code, 0, "{}", saved.stderr);
    let resolved = right.json(&["task", "show", child]);
    assert_eq!(resolved.get("parent"), shown.get("parent"));
    assert_eq!(resolved["kind"], kind);
    assert_eq!(resolved["project"], project);
    assert_eq!(resolved["conflicts"], json!([]));
    let after = right.json(&["task", "history", child]);
    let after = after.as_array().unwrap();
    assert_eq!(after.len(), history.as_array().unwrap().len() + 1);
    let last = after.last().unwrap();
    assert_eq!(last["op"], "move");
    assert_eq!(last["source"], "manual_edit");
    assert_eq!(last["set"], expected_set);
    assert_eq!(last["resolves"], conflicts[0]["ids"]);
}

#[test]
fn saving_a_body_edit_with_the_starting_parent_leaves_a_concurrent_move_intact() {
    let trail = projects();
    let original = create(&trail, "Original parent", &[]);
    let other = create(&trail, "New parent", &[]);
    let child = create(&trail, "Child", &["--parent", id(&original)]);
    let child = id(&child);
    let starting = trail.json(&["task", "show", child]);
    let original_line = format!("parent: {}", starting["parent"].as_str().unwrap());

    crate::conflicts::edit_markdown(&trail, child, |draft| {
        assert!(draft.lines().any(|line| line == original_line), "{draft}");
        trail.ok(&["task", "move", child, "--parent", id(&other)]);
        format!("{draft}\nA note written while the editor was open.\n")
    });

    let shown = trail.json(&["task", "show", child]);
    let other = trail.json(&["task", "show", id(&other)]);
    assert_eq!(shown["parent"], other["key"]);
    assert_eq!(shown["body"], "A note written while the editor was open.");
    let history = trail.json(&["task", "history", child]);
    let operations = history.as_array().unwrap();
    assert_eq!(operations.len(), 3);
    assert_eq!(operations[1]["op"], "move");
    assert_eq!(operations[1]["source"], "command");
    assert_eq!(operations[1]["set"], json!({"parent": other["key"]}));
    assert_eq!(operations[2]["op"], "set_body");
    assert_eq!(operations[2]["source"], "manual_edit");
}
