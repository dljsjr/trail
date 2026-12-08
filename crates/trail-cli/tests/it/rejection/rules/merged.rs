use crate::{Trail, task_files::edit_to};

use super::{new_child, repository};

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

    let original = trail.ok(&["md", "show", &child]);
    let edited = original.replace(
        "status: NOT STARTED",
        "status: COMPLETE\nresolution: WONTFIX",
    );
    let repair = edit_to(&trail, &child, &edited);
    assert_eq!(repair.code, 0, "{}", repair.stderr);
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
    peer.ok(&["task", "update", &task, "--blocked-by", &blocker]);
    peer.ok(&["sync", "--push"]);
    trail.ok(&["sync"]);
    let shown = trail.json(&["task", "show", &task]);
    assert_eq!(shown["status"], "NEEDS REVIEW");
    assert_eq!(shown["blocked_by"], serde_json::json!([blocker]));
    trail.ok(&["task", "update", &task, "--priority", "HIGH"]);
    let before = trail.json(&["task", "history", &task]);
    let original = trail.ok(&["md", "show", &task]);
    let edited = original.replace(
        &format!("blocked_by:\n  - {blocker}\n"),
        &format!("blocked_by:\n  - {blocker}\n  - {extra}\n"),
    );

    let refused = edit_to(&trail, &task, &edited);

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
fn merged_cycles_are_shown_by_relation_and_component_after_fast_forward() {
    let trail = repository();
    let [a, b, c, d, e] = ["A", "B", "C", "D", "E"].map(|title| create_id(&trail, title));
    let peer = join_origin(&trail);
    trail.ok(&["task", "update", &a, "--blocked-by", &b]);
    trail.ok(&["task", "update", &b, "--blocked-by", &c, "--depends-on", &c]);
    trail.ok(&["task", "update", &d, "--blocked-by", &e]);
    peer.ok(&[
        "task",
        "update",
        &c,
        "--blocked-by",
        &format!("{a},{d}"),
        "--depends-on",
        &b,
    ]);
    peer.ok(&["task", "update", &e, "--blocked-by", &d, "--related", &a]);
    peer.ok(&["sync", "--push"]);

    trail.ok(&["sync", "--push"]);
    peer.ok(&["sync"]);

    assert_eq!(
        trail.git(&["rev-parse", "refs/trail/data"]),
        peer.git(&["rev-parse", "refs/trail/data"])
    );
    let [a_key, b_key, c_key, d_key, e_key] = [&a, &b, &c, &d, &e].map(|id| key(&trail, id));
    let mut first_group = [&a_key, &b_key, &c_key];
    let mut second_group = [&d_key, &e_key];
    let mut dependency_group = [&b_key, &c_key];
    first_group.sort();
    second_group.sort();
    dependency_group.sort();
    let cycle = |relation: &str, tasks: &[&String]| serde_json::json!({ "kind": "cycle", "relation": relation, "tasks": tasks });
    let first = cycle("blocked_by", &first_group);
    let second = cycle("blocked_by", &second_group);
    let depends = cycle("depends_on", &dependency_group);
    for repo in [&trail, &peer] {
        for (id, expected) in [
            (&a, serde_json::json!([first])),
            (&b, serde_json::json!([first, depends])),
            (&c, serde_json::json!([first, depends])),
            (&d, serde_json::json!([second])),
            (&e, serde_json::json!([second])),
        ] {
            let shown = repo.json(&["task", "show", id]);
            assert_eq!(shown["conflicts"], serde_json::json!([]));
            assert_eq!(shown["rule_conflicts"], expected);
            let history = repo.json(&["task", "history", id]);
            assert!(
                history
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|change| change["source"] != "merge")
            );
        }
    }
    let keys = first_group.map(|key| format!("`{key}`")).join(", ");
    assert!(trail.ok(&["task", "show", &a]).ends_with(&format!(
        "\n\nRule conflicts:\n  A `blocked_by` cycle includes {keys}.\n"
    )));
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
    trail.ok(&["task", "update", &start, "--depends-on", &middle]);
    trail.ok(&["task", "update", &middle, "--depends-on", &end]);
    peer.ok(&["task", "update", &end, "--depends-on", &start]);
    peer.ok(&["sync", "--push"]);
    trail.ok(&["sync"]);
    assert_eq!(
        trail.json(&["task", "show", &end])["depends_on"],
        serde_json::json!([start])
    );
    let before = trail.git(&["rev-parse", "refs/trail/data"]);
    let original = trail.ok(&["md", "show", &start]);
    let edited = original.replace(
        &format!("depends_on:\n  - {middle}\n"),
        &format!("depends_on:\n  - {middle}\n  - {end}\n"),
    );

    let refused = edit_to(&trail, &start, &edited);

    assert_eq!(refused.code, 1, "{}", refused.stderr);
    assert!(
        refused.stderr.contains(&format!(
            "Adding `depends_on` from `{start}` to `{end}` would make a cycle"
        )),
        "{}",
        refused.stderr
    );
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);
    let edited = original.replace(&format!("depends_on:\n  - {middle}\n"), "");
    let repair = edit_to(&trail, &start, &edited);
    assert_eq!(repair.code, 0, "{}", repair.stderr);
    assert_eq!(
        trail.json(&["task", "show", &start])["depends_on"],
        serde_json::json!([])
    );
}
