use std::fs;

use crate::{
    Trail,
    task_files::{edit_to, saved_draft},
};

use super::{history_length, new_task, repository};

mod merged;

fn new_child(trail: &Trail, parent: &str, title: &str) -> String {
    trail.json(&[
        "task", "create", "-p", "APP", "-t", title, "--parent", parent,
    ])["key"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn family(trail: &Trail) -> (String, String) {
    let created = trail.json(&["task", "create", "-p", "APP", "-t", "Parent"]);
    let parent_id = created["id"].as_str().unwrap();
    let child = new_child(trail, parent_id, "Child");
    let shown = trail.json(&["task", "show", parent_id]);
    (shown["key"].as_str().unwrap().to_owned(), child)
}

fn blocked_pair(trail: &Trail) -> (String, String) {
    let blocker = trail.json(&["task", "create", "-p", "APP", "-t", "Blocker"]);
    let blocker_id = blocker["id"].as_str().unwrap();
    let task = trail.json(&[
        "task",
        "create",
        "-p",
        "APP",
        "-t",
        "Blocked",
        "--blocked-by",
        blocker_id,
    ]);
    let blocker = trail.json(&["task", "show", blocker_id]);
    (
        task["key"].as_str().unwrap().to_owned(),
        blocker["key"].as_str().unwrap().to_owned(),
    )
}
#[test]
fn closing_a_parent_with_an_open_subtask_saves_neither_the_change_nor_a_new_identity() {
    let trail = repository();
    let (parent, child) = family(&trail);
    trail.ok(&["task", "update", &parent, "--status", "NEEDS REVIEW"]);
    trail.git(&["config", "--unset", "trail.identity"]);
    let settings = trail.git(&["config", "--local", "--list"]);
    let before = trail.git(&["rev-parse", "refs/trail/data"]);
    let history = history_length(&trail, &parent);
    let markdown = trail.ok(&["md", "show", &parent]);

    for resolution in ["DONE", "WONTFIX"] {
        let refused = trail.run(&["task", "complete", &parent, "--resolution", resolution]);

        assert_eq!(refused.code, 1, "{}", refused.stderr);
        assert!(refused.stdout.is_empty(), "{}", refused.stdout);
        assert_eq!(
            refused.stderr,
            format!(
                "Error: Task `{parent}` can't be complete while subtask `{child}` is open\nHint: Complete `{child}` first.\n"
            )
        );
        assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);
        assert_eq!(trail.git(&["config", "--local", "--list"]), settings);
        assert_eq!(history_length(&trail, &parent), history);
        assert_eq!(trail.ok(&["md", "show", &parent]), markdown);
    }
}

#[test]
fn completing_a_parent_reports_the_open_child_before_the_open_blocker() {
    let trail = repository();
    let (parent, child) = family(&trail);
    let blocker = trail.json(&["task", "create", "-p", "APP", "-t", "Blocker"]);
    trail.ok(&[
        "task",
        "update",
        &parent,
        "--blocked-by",
        blocker["id"].as_str().unwrap(),
    ]);
    let before = trail.git(&["rev-parse", "refs/trail/data"]);

    let refused = trail.run(&["task", "complete", &parent, "--resolution", "DONE"]);

    assert_eq!(refused.code, 1);
    assert!(refused.stdout.is_empty());
    assert_eq!(
        refused.stderr,
        format!(
            "Error: Task `{parent}` can't be complete while subtask `{child}` is open\nHint: Complete `{child}` first.\n"
        )
    );
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);
}

#[test]
fn reopening_a_subtask_under_a_complete_parent_is_refused() {
    let trail = repository();
    let (parent, child) = family(&trail);
    trail.ok(&["task", "complete", &child, "--resolution", "WONTFIX"]);
    trail.ok(&["task", "complete", &parent, "--resolution", "WONTFIX"]);
    let before = trail.git(&["rev-parse", "refs/trail/data"]);

    let refused = trail.run(&["task", "reopen", &child]);

    assert_eq!(refused.code, 1, "{}", refused.stderr);
    assert!(refused.stdout.is_empty());
    assert_eq!(
        refused.stderr,
        format!(
            "Error: Subtask `{child}` can't be open while parent `{parent}` is complete\nHint: Reopen `{parent}` first.\n"
        )
    );
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);
    assert_eq!(trail.json(&["task", "show", &child])["status"], "COMPLETE");
}

#[test]
fn creating_a_subtask_under_a_complete_parent_is_refused() {
    let trail = repository();
    let parent = new_task(&trail, "Parent");
    trail.ok(&["task", "complete", &parent, "--resolution", "WONTFIX"]);
    let before = trail.git(&["rev-parse", "refs/trail/data"]);

    let refused = trail.run(&[
        "task",
        "create",
        "-p",
        "APP",
        "-t",
        "New child",
        "--parent",
        &parent,
    ]);

    assert_eq!(refused.code, 1, "{}", refused.stderr);
    assert!(refused.stdout.is_empty());
    assert_eq!(
        refused.stderr,
        format!(
            "Error: Can't create a subtask under complete parent `{parent}`\nHint: Reopen `{parent}` first.\n"
        )
    );
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);
    assert_eq!(trail.json(&["task", "list"]).as_array().unwrap().len(), 1);
}

#[test]
fn a_draft_cannot_close_a_parent_with_an_open_subtask() {
    let trail = repository();
    let (parent, child) = family(&trail);
    let before = trail.json(&["task", "history", &parent]);
    let written = trail.ok(&["md", "show", &parent]);
    let edited = written.replace("title: Parent", "title: Not kept").replace(
        "status: NOT STARTED",
        "status: COMPLETE\nresolution: WONTFIX",
    );

    let refused = edit_to(&trail, &parent, &edited);

    assert_eq!(refused.code, 1, "{}", refused.stderr);
    assert!(refused.stdout.is_empty());
    assert!(
        refused.stderr.contains(&format!(
            "Caused by: Task `{parent}` can't be complete while subtask `{child}` is open"
        )),
        "{}",
        refused.stderr
    );
    assert!(
        refused
            .stderr
            .contains(&format!("Hint: Complete `{child}` first.")),
        "{}",
        refused.stderr
    );
    assert_eq!(fs::read_to_string(saved_draft(&refused)).unwrap(), edited);
    assert_eq!(trail.ok(&["md", "show", &parent]), written);
    assert_eq!(trail.json(&["task", "history", &parent]), before);
}

#[test]
fn a_task_cant_enter_review_with_an_open_blocker() {
    let trail = repository();
    let (task, blocker) = blocked_pair(&trail);
    let before = trail.json(&["task", "history", &task]);

    let refused = trail.run(&["task", "update", &task, "--status", "NEEDS REVIEW"]);

    assert_eq!(refused.code, 1, "{}", refused.stderr);
    assert!(refused.stdout.is_empty());
    assert_eq!(
        refused.stderr,
        format!(
            "Error: Task `{task}` has an open blocker, `{blocker}`\nHint: Complete `{blocker}` first or remove the blocker link.\n"
        )
    );
    assert_eq!(trail.json(&["task", "history", &task]), before);
}

#[test]
fn an_open_blocker_prevents_done() {
    let trail = repository();
    let (task, blocker) = blocked_pair(&trail);
    let before = trail.git(&["rev-parse", "refs/trail/data"]);

    let refused = trail.run(&["task", "complete", &task, "--resolution", "DONE"]);

    assert_eq!(refused.code, 1, "{}", refused.stderr);
    assert!(
        refused
            .stderr
            .contains(&format!("open blocker, `{blocker}`"))
    );
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);
}

#[test]
fn reopening_a_blocker_of_a_task_in_review_is_refused() {
    let trail = repository();
    let (task, blocker) = blocked_pair(&trail);
    trail.ok(&["task", "complete", &blocker, "--resolution", "WONTFIX"]);
    trail.ok(&["task", "update", &task, "--status", "NEEDS REVIEW"]);
    let before = trail.json(&["task", "history", &blocker]);

    let refused = trail.run(&["task", "reopen", &blocker]);

    assert_eq!(refused.code, 1, "{}", refused.stderr);
    assert_eq!(
        refused.stderr,
        format!(
            "Error: Task `{blocker}` can't be open while it blocks `{task}`\nHint: Move `{task}` back to `IN PROGRESS` or remove the blocker link first.\n"
        )
    );
    assert_eq!(trail.json(&["task", "history", &blocker]), before);
}

#[test]
fn wontfix_closes_a_task_even_if_it_is_blocked() {
    let trail = repository();
    let (task, blocker) = blocked_pair(&trail);

    let closed = trail.json(&["task", "complete", &task, "--resolution", "WONTFIX"]);

    assert_eq!(closed["status"], "COMPLETE");
    assert_eq!(closed["resolution"], "WONTFIX");
    assert_eq!(closed["blocked_by"], serde_json::json!([blocker]));
}

#[test]
fn a_draft_cannot_introduce_a_relation_cycle() {
    let trail = repository();
    let first = new_task(&trail, "First");
    let second = new_task(&trail, "Second");
    trail.ok(&["task", "update", &first, "--depends-on", &second]);
    let original = trail.ok(&["md", "show", &second]);
    let edited = original.replacen("\n---\n", &format!("\ndepends_on:\n  - {first}\n---\n"), 1);
    let before = trail.git(&["rev-parse", "refs/trail/data"]);

    let refused = edit_to(&trail, &second, &edited);

    assert_eq!(refused.code, 1, "{}", refused.stderr);
    assert!(
        refused.stderr.contains("would make a cycle"),
        "{}",
        refused.stderr
    );
    assert_eq!(fs::read_to_string(saved_draft(&refused)).unwrap(), edited);
    assert_eq!(trail.ok(&["md", "show", &second]), original);
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);
}
