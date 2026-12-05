use crate::Trail;

use super::{add_link, close_in_file, new_child, replace, repository, task_file};

fn join_origin(local: &Trail) -> Trail {
    let remote = local.fixture.bare_repo("origin");
    let remote = remote.to_str().unwrap();
    local.git(&["remote", "add", "origin", remote]);
    local.ok(&["sync", "--push"]);
    let peer = Trail::default();
    peer.git(&["remote", "add", "origin", remote]);
    peer.ok(&["sync"]);
    peer
}

fn create_id(trail: &Trail, title: &str) -> String {
    trail.json(&["task", "create", "-p", "APP", "-t", title])["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn key(trail: &Trail, id: &str) -> String {
    trail.json(&["task", "show", id])["key"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn a_merged_open_subtask_is_shown_on_both_tasks_without_a_history_change() {
    let trail = repository();
    let parent_id = create_id(&trail, "Parent");
    let peer = join_origin(&trail);
    trail.ok(&["task", "complete", &parent_id, "--resolution", "WONTFIX"]);
    let child = new_child(&peer, &parent_id, "Child");
    let history = |repo: &Trail, task: &str| -> Vec<_> {
        repo.json(&["task", "history", task])
            .as_array()
            .unwrap()
            .iter()
            .map(|change| change["id"].clone())
            .collect()
    };
    let parent_history = history(&trail, &parent_id);
    let child_history = history(&peer, &child);
    peer.ok(&["sync", "--push"]);

    trail.ok(&["sync"]);

    let parent = key(&trail, &parent_id);
    let expected = serde_json::json!([{
        "kind": "open_subtask", "parent": parent, "subtask": child,
    }]);
    for task in [&parent, &child] {
        let shown = trail.json(&["task", "show", task]);
        assert_eq!(shown["conflicts"], serde_json::json!([]));
        assert_eq!(shown["rule_conflicts"], expected);
        let text = trail.ok(&["task", "show", task]);
        assert!(text.ends_with(&format!(
            "\n\nRule conflicts:\n  Task `{parent}` is complete while subtask `{child}` is open.\n"
        )));
    }
    assert_eq!(history(&trail, &parent_id), parent_history);
    assert_eq!(history(&trail, &child), child_history);
}

#[test]
fn a_merged_parent_violation_allows_repairs_but_not_a_second_open_child() {
    let trail = repository();
    let parent = create_id(&trail, "Parent");
    let peer = join_origin(&trail);
    trail.ok(&["task", "complete", &parent, "--resolution", "WONTFIX"]);
    let child = new_child(&peer, &parent, "Child");
    peer.ok(&["sync", "--push"]);

    trail.ok(&["sync"]);

    assert_eq!(trail.json(&["task", "show", &parent])["status"], "COMPLETE");
    assert_eq!(
        trail.json(&["task", "show", &child])["status"],
        "NOT STARTED"
    );
    trail.ok(&["task", "update", &parent, "--priority", "HIGH"]);
    let before = trail.git(&["rev-parse", "refs/trail/data"]);

    let refused = trail.run(&[
        "task",
        "create",
        "-p",
        "APP",
        "-t",
        "Another child",
        "--parent",
        &parent,
    ]);
    assert_eq!(refused.code, 1, "{}", refused.stderr);
    let parent_key = key(&trail, &parent);
    assert!(
        refused
            .stderr
            .contains(&format!("complete parent `{parent_key}`"))
    );
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);

    close_in_file(&task_file(&trail, &child), "WONTFIX");
    assert_eq!(trail.json(&["task", "show", &child])["status"], "COMPLETE");
}

#[test]
fn a_merged_open_blocker_is_shown_for_review_and_done_but_not_wontfix() {
    let trail = repository();
    let [review, done, wontfix, blocker] =
        ["Review", "Done", "Wontfix", "Blocker"].map(|title| create_id(&trail, title));
    let peer = join_origin(&trail);
    trail.ok(&["task", "update", &review, "--status", "NEEDS REVIEW"]);
    trail.ok(&["task", "complete", &done, "--resolution", "DONE"]);
    trail.ok(&["task", "complete", &wontfix, "--resolution", "WONTFIX"]);
    for task in [&review, &done, &wontfix] {
        peer.ok(&["task", "update", task, "--blocked-by", &blocker]);
    }
    peer.ok(&["sync", "--push"]);

    trail.ok(&["sync"]);

    let mut protected = [key(&trail, &review), key(&trail, &done)];
    protected.sort();
    let blocker_key = key(&trail, &blocker);
    let expected = protected.each_ref().map(
        |task| serde_json::json!({ "kind": "open_blocker", "task": task, "blocker": blocker_key }),
    );
    assert_eq!(
        trail.json(&["task", "show", &blocker])["rule_conflicts"],
        serde_json::json!(expected)
    );
    for (task, expected) in protected.iter().zip(expected) {
        assert_eq!(
            trail.json(&["task", "show", task])["rule_conflicts"],
            serde_json::json!([expected])
        );
        assert!(trail.ok(&["task", "show", task]).ends_with(&format!(
            "\n\nRule conflicts:\n  Task `{task}` has an open blocker, `{blocker_key}`.\n"
        )));
    }
    assert_eq!(
        trail.json(&["task", "show", &wontfix])["rule_conflicts"],
        serde_json::json!([])
    );
}

#[test]
fn a_link_only_edit_cant_add_a_second_open_blocker_to_a_merged_violation() {
    let trail = repository();
    let task_id = create_id(&trail, "Task");
    let blocker_id = create_id(&trail, "First blocker");
    let extra_id = create_id(&trail, "Second blocker");
    let task = key(&trail, &task_id);
    let blocker = key(&trail, &blocker_id);
    let extra = key(&trail, &extra_id);
    let peer = join_origin(&trail);
    trail.ok(&["task", "update", &task, "--status", "NEEDS REVIEW"]);
    add_link(&task_file(&peer, &task), "blocked_by", &blocker);
    peer.ok(&["sync", "--push"]);
    trail.ok(&["sync"]);
    let shown = trail.json(&["task", "show", &task]);
    assert_eq!(shown["status"], "NEEDS REVIEW");
    assert_eq!(shown["blocked_by"], serde_json::json!([blocker]));
    trail.ok(&["task", "update", &task, "--priority", "HIGH"]);
    let before = trail.json(&["task", "history", &task]);
    let path = task_file(&trail, &task);
    replace(
        &path,
        &format!("blocked_by:\n  - {blocker}\n"),
        &format!("blocked_by:\n  - {blocker}\n  - {extra}\n"),
    );

    let refused = trail.run(&["task", "show", &task]);

    assert_eq!(refused.code, 1, "{}", refused.stderr);
    assert!(
        refused.stderr.contains(&format!("open blocker, `{extra}`")),
        "{}",
        refused.stderr
    );
    assert_eq!(trail.json(&["task", "history", &task]), before);
    assert_eq!(
        trail.json(&["task", "show", &task])["blocked_by"],
        serde_json::json!([blocker])
    );
    trail.ok(&["task", "complete", &blocker, "--resolution", "WONTFIX"]);
    trail.ok(&["task", "complete", &task, "--resolution", "DONE"]);
}

#[test]
fn a_new_cyclic_edge_is_refused_even_between_tasks_already_in_a_cycle() {
    let trail = repository();
    let start_id = create_id(&trail, "Start");
    let middle_id = create_id(&trail, "Middle");
    let end_id = create_id(&trail, "End");
    let start = key(&trail, &start_id);
    let middle = key(&trail, &middle_id);
    let end = key(&trail, &end_id);
    let peer = join_origin(&trail);
    let path = task_file(&trail, &start);
    add_link(&path, "depends_on", &middle);
    add_link(&task_file(&trail, &middle), "depends_on", &end);
    trail.ok(&["task", "list"]);
    add_link(&task_file(&peer, &end), "depends_on", &start);
    peer.ok(&["sync", "--push"]);
    trail.ok(&["sync"]);
    assert_eq!(
        trail.json(&["task", "show", &end])["depends_on"],
        serde_json::json!([start])
    );
    let before = trail.git(&["rev-parse", "refs/trail/data"]);
    replace(
        &path,
        &format!("depends_on:\n  - {middle}\n"),
        &format!("depends_on:\n  - {middle}\n  - {end}\n"),
    );

    let refused = trail.run(&["task", "show", &start]);

    assert_eq!(refused.code, 1, "{}", refused.stderr);
    assert!(
        refused.stderr.contains(&format!(
            "Adding `depends_on` from `{start}` to `{end}` would make a cycle"
        )),
        "{}",
        refused.stderr
    );
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);
    replace(&path, &format!("depends_on:\n  - {middle}\n"), "");
    assert_eq!(
        trail.json(&["task", "show", &start])["depends_on"],
        serde_json::json!([])
    );
}
