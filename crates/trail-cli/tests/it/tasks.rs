use serde_json::json;

use crate::Trail;

fn board() -> Trail {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    trail.ok(&["project", "create", "OPS", "--name", "Operations"]);
    trail
}

fn create(trail: &Trail, args: &[&str]) -> String {
    let args: Vec<&str> = ["task", "create"]
        .into_iter()
        .chain(args.iter().copied())
        .collect();
    trail.json(&args)["key"].as_str().unwrap().to_owned()
}

fn keys(list: &serde_json::Value) -> Vec<&str> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|task| task["key"].as_str().unwrap())
        .collect()
}

#[test]
fn task_create_prints_the_new_task() {
    let trail = board();

    let stdout = trail.ok(&["task", "create", "-p", "APP", "-t", "First task"]);

    assert!(stdout.starts_with("APP-"), "{stdout}");
    assert!(
        stdout.contains(
            ": First task\nStatus:     NOT STARTED\nPriority:   MEDIUM\nKind:       TASK\n"
        ),
        "{stdout}"
    );
    assert!(stdout.contains("\nReporter:   Test User ("), "{stdout}");
}

#[test]
fn task_create_prints_the_new_task_in_json_with_every_option_applied() {
    let trail = board();

    let task = trail.json(&[
        "task",
        "create",
        "-p",
        "APP",
        "-t",
        "A bug",
        "-k",
        "bug",
        "--priority",
        "high",
        "--desc",
        "Line one\nLine two",
    ]);

    assert_eq!(task["title"], "A bug");
    assert_eq!(task["status"], "NOT STARTED");
    assert_eq!(task["priority"], "HIGH");
    assert_eq!(task["kind"], "BUG");
    assert_eq!(task["project"], "APP");
    assert_eq!(task["body"], "Line one\nLine two");
    assert_eq!(task["resolution"], json!(null));
    assert_eq!(task["assignee"], json!(null));
    assert_eq!(task["reporter"]["name"], "Test User");
    assert!(task["key"].as_str().unwrap().starts_with("APP-"));
}

#[test]
fn task_create_with_a_parent_makes_a_subtask() {
    let trail = board();
    let parent = create(&trail, &["-p", "APP", "-t", "Parent"]);

    let child = trail.json(&[
        "task", "create", "-p", "APP", "-t", "Child", "--parent", &parent,
    ]);

    assert_eq!(child["kind"], "SUBTASK");
    assert_eq!(child["parent"], parent.as_str());
}

#[test]
fn task_show_prints_what_create_printed() {
    let trail = board();
    let created = trail.json(&[
        "task",
        "create",
        "-p",
        "APP",
        "-t",
        "First task",
        "--desc",
        "Body text",
    ]);
    let key = created["key"].as_str().unwrap();

    assert_eq!(trail.json(&["task", "show", key]), created);
    let text = trail.ok(&["task", "show", key]);
    assert!(text.starts_with(&format!("{key}: First task\n")), "{text}");
    assert!(text.ends_with("\n\nBody text\n"), "{text}");
}

#[test]
fn task_list_prints_every_task_oldest_first_and_filters_by_project_status_and_parent() {
    let trail = board();
    let first = create(&trail, &["-p", "APP", "-t", "First task"]);
    let second = create(&trail, &["-p", "OPS", "-t", "Second task"]);
    let third = create(&trail, &["-p", "APP", "-t", "Third task", "-k", "BUG"]);
    let child = create(&trail, &["-p", "APP", "-t", "Child", "--parent", &first]);
    trail.ok(&["task", "pickup", &second]);

    assert_eq!(
        keys(&trail.json(&["task", "list"])),
        [&first, &second, &third, &child]
    );
    assert_eq!(
        keys(&trail.json(&["task", "list", "-p", "APP"])),
        [&first, &third, &child]
    );
    assert_eq!(
        keys(&trail.json(&["task", "list", "-s", "in progress"])),
        [&second]
    );
    assert_eq!(
        keys(&trail.json(&["task", "list", "--parent", &first])),
        [&child]
    );
    assert_eq!(
        trail.ok(&["task", "list", "-p", "OPS"]),
        format!("{second}  TASK  IN PROGRESS  MEDIUM  Second task\n")
    );
    assert_eq!(
        trail.ok(&["task", "list", "-s", "complete"]),
        "No tasks found.\n"
    );
    assert_eq!(trail.json(&["task", "list", "-s", "complete"]), json!([]));
}

#[test]
fn task_update_changes_the_named_fields_only() {
    let trail = board();
    let key = create(&trail, &["-p", "APP", "-t", "Original"]);

    let task = trail.json(&[
        "task",
        "update",
        &key,
        "-t",
        "Renamed",
        "--priority",
        "low",
        "-s",
        "needs_review",
        "--desc",
        "Body text",
    ]);

    assert_eq!(task["title"], "Renamed");
    assert_eq!(task["priority"], "LOW");
    assert_eq!(task["status"], "NEEDS REVIEW");
    assert_eq!(task["body"], "Body text");
    let text = trail.ok(&["task", "update", &key, "--priority", "HIGH"]);
    assert!(text.contains("\nPriority:   HIGH\n"), "{text}");
    assert!(text.contains("\nStatus:     NEEDS REVIEW\n"), "{text}");
}

#[test]
fn task_update_sets_and_clears_the_assignee_by_identity_id() {
    let trail = board();
    let key = create(&trail, &["-p", "APP", "-t", "Task"]);
    let picked = trail.json(&["task", "pickup", &key]);
    let id = picked["assignee"]["id"].as_str().unwrap();

    let cleared = trail.json(&["task", "update", &key, "-a", "none"]);
    let assigned = trail.json(&["task", "update", &key, "-a", id]);

    assert_eq!(cleared["assignee"], json!(null));
    assert_eq!(assigned["assignee"], picked["assignee"]);
}

#[test]
fn task_pickup_starts_the_task_for_the_clone_identity() {
    let trail = board();
    let key = create(&trail, &["-p", "APP", "-t", "Task"]);

    let task = trail.json(&["task", "pickup", &key]);

    assert_eq!(task["status"], "IN PROGRESS");
    assert_eq!(task["assignee"]["name"], "Test User");
    assert_eq!(task["assignee"], task["reporter"]);
    let text = trail.ok(&["task", "pickup", &key]);
    assert!(text.contains("\nStatus:     IN PROGRESS\n"), "{text}");
}

#[test]
fn task_complete_sets_the_status_and_resolution_and_reopen_clears_the_resolution() {
    let trail = board();
    let key = create(&trail, &["-p", "APP", "-t", "Task"]);

    let done = trail.json(&["task", "complete", &key, "--resolution", "wontfix"]);
    let reopened = trail.json(&["task", "reopen", &key]);
    let text = trail.ok(&["task", "complete", &key, "--resolution", "DONE"]);

    assert_eq!(done["status"], "COMPLETE");
    assert_eq!(done["resolution"], "WONTFIX");
    assert_eq!(reopened["status"], "IN PROGRESS");
    assert_eq!(reopened["resolution"], json!(null));
    assert!(text.contains("\nResolution: DONE\n"), "{text}");
    let text = trail.ok(&["task", "reopen", &key]);
    assert!(text.contains("\nStatus:     IN PROGRESS\n"), "{text}");
    assert!(!text.contains("Resolution"), "{text}");
}

#[test]
fn a_value_outside_the_vocabulary_is_a_usage_error_that_lists_the_accepted_values() {
    let trail = board();

    for (args, accepted) in [
        (
            &[
                "task",
                "create",
                "-p",
                "APP",
                "-t",
                "x",
                "--priority",
                "urgent",
            ][..],
            "LOW, MEDIUM, HIGH",
        ),
        (
            &["task", "create", "-p", "APP", "-t", "x", "-k", "epic"],
            "TASK, BUG, SUBTASK",
        ),
        (
            &["task", "list", "-s", "stuck"],
            "NOT STARTED, IN PROGRESS, NEEDS REVIEW, COMPLETE",
        ),
        (
            &["task", "complete", "APP-abcd", "--resolution", "maybe"],
            "DONE, WONTFIX",
        ),
    ] {
        let run = trail.run(args);

        assert_eq!(run.code, 2, "{args:?}: {}", run.stderr);
        assert_eq!(run.stdout, "");
        assert!(
            run.stderr.contains(&format!("Use one of: {accepted}")),
            "{}",
            run.stderr
        );
    }
}

#[test]
fn other_malformed_task_arguments_are_usage_errors() {
    let trail = board();

    for args in [
        &["task", "create", "-p", "APP"][..],
        &["task", "create", "-p", "APP", "-t", ""],
        &["task", "create", "-p", "APP", "-t", "two\nlines"],
        &["task", "create", "-p", "APP", "-t", "x", "--desc", "a\rb"],
        &["task", "create", "-p", "app", "-t", "x"],
        &["task", "show", "not a key"],
        &["task", "update", "APP-abcd", "-a", "someone"],
        &["task", "complete", "APP-abcd"],
    ] {
        let run = trail.run(args);

        assert_eq!(run.code, 2, "{args:?}: {}", run.stderr);
        assert_eq!(run.stdout, "");
        assert!(run.stderr.starts_with("Error: "), "{}", run.stderr);
    }
}

#[test]
fn the_board_refuses_what_its_rules_forbid() {
    let trail = board();
    let key = create(&trail, &["-p", "APP", "-t", "Task"]);

    for (args, message) in [
        (
            vec!["task", "update", &key, "-s", "complete"],
            "A completed task needs a resolution. Use `trail task complete <task> --resolution DONE`.",
        ),
        (
            vec!["task", "update", &key],
            "There is no change to write. Give at least one field to change, such as --title or --status.",
        ),
        (
            vec!["task", "create", "-p", "NOPE", "-t", "x"],
            "There is no project with the key NOPE.",
        ),
        (
            vec!["task", "create", "-p", "APP", "-t", "x", "-k", "subtask"],
            "Only a subtask has a parent, and every subtask needs one.",
        ),
    ] {
        let run = trail.run(&args);

        assert_eq!(run.code, 1, "{args:?}: {}", run.stderr);
        assert_eq!(run.stdout, "");
        assert!(run.stderr.contains(message), "{args:?}: {}", run.stderr);
    }
}
