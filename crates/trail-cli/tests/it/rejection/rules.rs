use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::Trail;

use super::{history_length, new_task, replace, repository, saved_copies};

mod merged;

fn task_file(trail: &Trail, key: &str) -> PathBuf {
    trail.dir.join(format!(".trail/tasks/APP/{key}.md"))
}

fn close_in_file(path: &Path, resolution: &str) -> String {
    replace(
        path,
        "status: NOT STARTED",
        &format!("status: COMPLETE\nresolution: {resolution}"),
    )
}

fn add_link(path: &Path, relation: &str, peer: &str) -> String {
    replace(
        path,
        "\n---\n",
        &format!("\n{relation}:\n  - {peer}\n---\n"),
    )
}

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
    let file = task_file(&trail, &parent);
    trail.ok(&["task", "update", &parent, "--status", "NEEDS REVIEW"]);
    trail.git(&["config", "--unset", "trail.identity"]);
    let settings = trail.git(&["config", "--local", "--list"]);
    let before = trail.git(&["rev-parse", "refs/trail/data"]);
    let history = history_length(&trail, &parent);
    let bytes = std::fs::read(&file).unwrap();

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
        assert_eq!(std::fs::read(&file).unwrap(), bytes);
    }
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
    let (parent, _) = new_task(&trail, "Parent");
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
fn a_file_that_closes_a_parent_is_refused_but_an_unrelated_edit_is_imported() {
    let trail = repository();
    let other = trail.json(&["task", "create", "-p", "APP", "-t", "Other"]);
    let other_id = other["id"].as_str().unwrap();
    let (parent, child) = family(&trail);
    let other = trail.json(&["task", "show", other_id]);
    let other_key = other["key"].as_str().unwrap();
    let before = trail.json(&["task", "history", &parent]);
    let parent_file = task_file(&trail, &parent);
    let written = fs::read_to_string(&parent_file).unwrap();
    close_in_file(&parent_file, "WONTFIX");
    let edited = replace(&parent_file, "title: Parent", "title: Not kept");
    replace(&task_file(&trail, other_key), "title: Other", "title: Kept");

    let refused = trail.run(&["task", "list"]);

    assert_eq!(refused.code, 1, "{}", refused.stderr);
    assert!(refused.stdout.is_empty());
    assert!(
        refused.stderr.contains(&format!(
            "Caused by: Task `{parent}` can't be complete while subtask `{child}` is open\nHint: Complete `{child}` first.\n"
        )),
        "{}",
        refused.stderr
    );
    let [saved] = saved_copies(&trail).try_into().unwrap();
    assert_eq!(fs::read_to_string(saved).unwrap(), edited);
    assert_eq!(fs::read_to_string(parent_file).unwrap(), written);
    assert_eq!(trail.json(&["task", "history", &parent]), before);
    let history = trail.json(&["task", "history", other_key]);
    let [_, kept]: &[_; 2] = history.as_array().unwrap().as_slice().try_into().unwrap();
    assert_eq!(kept["source"], "manual_edit");
    assert_eq!(kept["set"], serde_json::json!({"title": "Kept"}));
}

#[test]
fn closing_a_parent_and_its_subtask_in_one_file_batch_succeeds() {
    let trail = repository();
    let (parent, child) = family(&trail);
    close_in_file(&task_file(&trail, &parent), "WONTFIX");
    close_in_file(&task_file(&trail, &child), "WONTFIX");

    let listed = trail.json(&["task", "list"]);

    assert_eq!(listed.as_array().unwrap().len(), 2);
    for task in listed.as_array().unwrap() {
        assert_eq!(task["status"], "COMPLETE");
        assert_eq!(task["resolution"], "WONTFIX");
        let key = task["key"].as_str().unwrap();
        let history = trail.json(&["task", "history", key]);
        let [_, first, second]: &[_; 3] =
            history.as_array().unwrap().as_slice().try_into().unwrap();
        assert_eq!(first["source"], "manual_edit");
        assert_eq!(second["source"], "manual_edit");
    }
    assert!(saved_copies(&trail).is_empty());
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
fn a_file_batch_rechecks_a_parent_close_when_its_childs_close_is_refused() {
    let trail = repository();
    let blocker = trail.json(&["task", "create", "-p", "APP", "-t", "Blocker"]);
    let blocker_id = blocker["id"].as_str().unwrap();
    let parent = trail.json(&["task", "create", "-p", "APP", "-t", "Parent"]);
    let parent_id = parent["id"].as_str().unwrap();
    let child = trail.json(&[
        "task",
        "create",
        "-p",
        "APP",
        "-t",
        "Child",
        "--parent",
        parent_id,
        "--blocked-by",
        blocker_id,
    ]);
    let child = child["key"].as_str().unwrap();
    let parent = trail.json(&["task", "show", parent_id]);
    let parent = parent["key"].as_str().unwrap();
    let blocker = trail.json(&["task", "show", blocker_id]);
    let blocker = blocker["key"].as_str().unwrap();
    let paths = [task_file(&trail, parent), task_file(&trail, child)];
    let [parent_bytes, child_bytes] = paths
        .each_ref()
        .map(|path| fs::read_to_string(path).unwrap());
    let before = trail.git(&["rev-parse", "refs/trail/data"]);
    let parent_edit = close_in_file(&paths[0], "WONTFIX");
    let child_edit = close_in_file(&paths[1], "DONE");

    let refused = trail.run(&["task", "list"]);

    assert_eq!(refused.code, 1, "{}", refused.stderr);
    assert!(refused.stdout.is_empty());
    assert!(
        refused
            .stderr
            .contains(&format!("open blocker, `{blocker}`")),
        "{}",
        refused.stderr
    );
    assert!(
        refused
            .stderr
            .contains(&format!("subtask `{child}` is open")),
        "{}",
        refused.stderr
    );
    let saved: std::collections::BTreeSet<_> = saved_copies(&trail)
        .into_iter()
        .map(|path| fs::read_to_string(path).unwrap())
        .collect();
    assert_eq!(saved, [parent_edit, child_edit].into());
    assert_eq!(fs::read_to_string(&paths[0]).unwrap(), parent_bytes);
    assert_eq!(fs::read_to_string(&paths[1]).unwrap(), child_bytes);
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);
}

#[test]
fn two_files_that_add_a_cycle_are_both_refused() {
    let trail = repository();
    let first = trail.json(&["task", "create", "-p", "APP", "-t", "First"]);
    let first_id = first["id"].as_str().unwrap();
    let (second, second_file) = new_task(&trail, "Second");
    let first = trail.json(&["task", "show", first_id]);
    let first = first["key"].as_str().unwrap();
    let first_file = task_file(&trail, first);
    let before = trail.git(&["rev-parse", "refs/trail/data"]);
    let first_edit = add_link(&first_file, "depends_on", &second);
    let second_edit = add_link(&second_file, "depends_on", first);

    let refused = trail.run(&["task", "list"]);

    assert_eq!(refused.code, 1, "{}", refused.stderr);
    assert!(refused.stdout.is_empty());
    assert!(
        refused.stderr.contains(&format!(
            "Adding `depends_on` from `{first}` to `{second}` would make a cycle"
        )),
        "{}",
        refused.stderr
    );
    assert!(
        refused.stderr.contains(&format!(
            "Adding `depends_on` from `{second}` to `{first}` would make a cycle"
        )),
        "{}",
        refused.stderr
    );
    let saved: std::collections::BTreeSet<_> = saved_copies(&trail)
        .into_iter()
        .map(|path| fs::read_to_string(path).unwrap())
        .collect();
    assert_eq!(saved, [first_edit, second_edit].into());
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);
}
