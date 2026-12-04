use crate::Trail;

use super::{history_length, new_task, repository};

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

#[test]
fn closing_a_parent_with_an_open_subtask_saves_neither_the_change_nor_a_new_identity() {
    let trail = repository();
    let (parent, child) = family(&trail);
    let file = trail.dir.join(format!(".trail/tasks/APP/{parent}.md"));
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
