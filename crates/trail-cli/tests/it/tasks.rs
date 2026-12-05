use serde_json::json;

use crate::Trail;

#[test]
fn task_help_lists_possible_values_and_defaults_from_the_schema() {
    let cli = Trail::default();
    let schema = trail_schema::Schema::format_1();
    let possible_values = |words: Vec<&str>| {
        let listed = words
            .into_iter()
            .map(|word| {
                if word.contains(' ') {
                    format!("{word:?}")
                } else {
                    word.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        format!("[possible values: {listed}]")
    };
    let kinds = possible_values(
        schema
            .task_kinds()
            .iter()
            .map(|kind| kind.as_str())
            .collect(),
    );
    let statuses = possible_values(
        schema
            .task_statuses()
            .iter()
            .map(|status| status.as_str())
            .collect(),
    );
    let priorities = possible_values(
        schema
            .task_priorities()
            .iter()
            .map(|priority| priority.as_str())
            .collect(),
    );
    let resolutions = possible_values(
        schema
            .task_resolutions()
            .iter()
            .map(|resolution| resolution.as_str())
            .collect(),
    );
    let kind_default = format!(
        "[default: {} with --parent, otherwise {}]",
        schema.default_task_kind(true).as_str(),
        schema.default_task_kind(false).as_str(),
    );
    let priority_default = format!("[default: {}]", schema.default_task_priority().as_str());

    for (command, fragments) in [
        (
            "create",
            vec![&kinds, &kind_default, &priorities, &priority_default],
        ),
        ("list", vec![&statuses]),
        ("update", vec![&statuses, &priorities]),
        ("complete", vec![&resolutions]),
    ] {
        let run = cli.run(&["task", command, "--help"]);
        assert_eq!(run.code, 0);
        for fragment in fragments {
            assert!(
                run.stdout.contains(fragment),
                "{fragment:?}: {}",
                run.stdout
            );
        }
    }
}

fn session() -> Trail {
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
    let trail = session();

    let stdout = trail.ok(&["task", "create", "-p", "APP", "-t", "First task"]);

    assert!(stdout.starts_with("APP-"), "{stdout}");
    assert!(
        stdout.contains(
            ": First task\nStatus:     NOT STARTED\nPriority:   MEDIUM\nKind:       TASK\n"
        ),
        "{stdout}"
    );
    assert!(stdout.contains("\nReporter:   Test User\n"), "{stdout}");
}

#[test]
fn task_create_prints_the_new_task_in_json_with_every_option_applied() {
    let trail = session();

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
    assert_eq!(task.get("resolution"), None);
    let assignee = trail_schema::UNASSIGNED;
    assert_eq!(
        task["assignee"],
        json!({"id": assignee.to_string(), "name": "UNASSIGNED"})
    );
    let store = trail_store::Store::open(trail.backend()).unwrap();
    let identities = store.snapshot().unwrap();
    assert!(
        identities
            .log(trail_op::EntityType::Identity, assignee)
            .unwrap()
            .is_none()
    );
    assert_eq!(task["reporter"]["name"], "Test User");
    assert!(task["key"].as_str().unwrap().starts_with("APP-"));
}

#[test]
fn task_create_with_a_parent_makes_a_subtask() {
    let trail = session();
    let parent = create(&trail, &["-p", "APP", "-t", "Parent"]);

    let child = trail.json(&[
        "task", "create", "-p", "APP", "-t", "Child", "--parent", &parent,
    ]);

    assert_eq!(child["kind"], "SUBTASK");
    assert_eq!(child["parent"], parent.as_str());
}

#[test]
fn task_show_prints_what_create_printed() {
    let trail = session();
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

    let mut shown = trail.json(&["task", "show", key]);
    assert_eq!(
        shown.as_object_mut().unwrap().remove("conflicts"),
        Some(json!([]))
    );
    assert_eq!(
        shown.as_object_mut().unwrap().remove("rule_conflicts"),
        Some(json!([]))
    );
    assert_eq!(shown, created);
    assert_eq!(trail.json(&["task", "list"]), json!([created]));
    let text = trail.ok(&["task", "show", key]);
    assert!(text.starts_with(&format!("{key}: First task\n")), "{text}");
    assert!(text.ends_with("\n\nBody text\n"), "{text}");
}

#[test]
fn task_show_prints_the_relations_that_a_hand_edit_added() {
    let trail = session();
    let task = create(&trail, &["-p", "APP", "-t", "Blocked"]);
    let first = create(&trail, &["-p", "APP", "-t", "First"]);
    let second = create(&trail, &["-p", "OPS", "-t", "Second"]);
    let file = trail.dir.join(format!(".trail/tasks/APP/{task}.md"));
    let text = std::fs::read_to_string(&file).unwrap();
    let page = text.strip_suffix("---\n").unwrap();
    std::fs::write(
        &file,
        format!("{page}blocked_by:\n  - {second}\n  - {first}\nrelated:\n  - {first}\n---\n"),
    )
    .unwrap();

    let shown = trail.json(&["task", "show", &task]);
    let text = trail.ok(&["task", "show", &task]);

    assert_eq!(shown["blocked_by"], json!([first, second]));
    assert_eq!(shown["depends_on"], json!([]));
    assert_eq!(shown["related"], json!([first]));
    assert!(
        text.contains(&format!(
            "Blocked by: {first}, {second}\nRelated:    {first}\n"
        )),
        "{text}"
    );
    assert!(!text.contains("Depends on"), "{text}");
}

#[test]
fn task_list_prints_every_task_oldest_first_and_filters_by_project_status_and_parent() {
    let trail = session();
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
    let trail = session();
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
fn task_update_accepts_identity_labels_and_the_unassign_flag() {
    let trail = session();
    let key = create(&trail, &["-p", "APP", "-t", "Task"]);
    let initial = trail.json(&["task", "show", &key]);
    let assigned = trail.json(&["task", "update", &key, "-a", "Test User"]);
    assert_eq!(assigned["assignee"], initial["reporter"]);

    let unassigned = trail.json(&["task", "update", &key, "--unassign"]);
    assert_eq!(unassigned["assignee"], initial["assignee"]);
    let changes = trail.json(&["task", "history", &key]);
    let unset_assignee = changes.as_array().unwrap().last().unwrap();
    assert_eq!(unset_assignee["op"], "set_field");
    assert_eq!(unset_assignee["set"]["assignee"], initial["assignee"]);

    let id = initial["reporter"]["id"].as_str().unwrap();
    assert_eq!(
        trail.json(&["task", "update", &key, "--assignee", id])["assignee"],
        initial["reporter"]
    );
    assert_eq!(
        trail.json(&["task", "update", &key, "--assignee", "UNASSIGNED"])["assignee"],
        initial["assignee"]
    );
}

#[test]
fn task_pickup_starts_the_task_for_the_clone_identity() {
    let trail = session();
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
    let trail = session();
    let key = create(&trail, &["-p", "APP", "-t", "Task"]);

    let done = trail.json(&["task", "complete", &key, "--resolution", "wontfix"]);
    let reopened = trail.json(&["task", "reopen", &key]);
    let text = trail.ok(&["task", "complete", &key, "--resolution", "DONE"]);

    assert_eq!(done["status"], "COMPLETE");
    assert_eq!(done["resolution"], "WONTFIX");
    assert_eq!(reopened["status"], "IN PROGRESS");
    assert_eq!(reopened.get("resolution"), None);
    assert!(text.contains("\nResolution: DONE\n"), "{text}");
    let text = trail.ok(&["task", "reopen", &key]);
    assert!(text.contains("\nStatus:     IN PROGRESS\n"), "{text}");
    assert!(!text.contains("Resolution"), "{text}");
}

#[test]
fn a_value_outside_the_schema_is_a_usage_error_that_lists_the_accepted_values() {
    let trail = session();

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
            "LOW, MEDIUM, or HIGH",
        ),
        (
            &["task", "create", "-p", "APP", "-t", "x", "-k", "epic"],
            "TASK, BUG, or SUBTASK",
        ),
        (
            &["task", "list", "-s", "stuck"],
            "NOT STARTED, IN PROGRESS, NEEDS REVIEW, or COMPLETE",
        ),
        (
            &["task", "complete", "APP-abcd", "--resolution", "maybe"],
            "DONE or WONTFIX",
        ),
    ] {
        let run = trail.run(args);

        assert_eq!(run.code, 2, "{args:?}: {}", run.stderr);
        assert_eq!(run.stdout, "");
        assert!(
            run.stderr.contains(&format!(": must be {accepted}\n")),
            "{}",
            run.stderr
        );
    }
}

#[test]
fn other_malformed_task_arguments_are_usage_errors() {
    let trail = session();

    for args in [
        &["task", "create", "-p", "APP"][..],
        &["task", "create", "-p", "APP", "-t", ""],
        &["task", "create", "-p", "APP", "-t", "two\nlines"],
        &["task", "create", "-p", "APP", "-t", "x", "--desc", "a\rb"],
        &["task", "create", "-p", "app", "-t", "x"],
        &["task", "show", "not a key"],
        &["task", "update", "APP-abcd", "-a"],
        &["task", "complete", "APP-abcd"],
    ] {
        let run = trail.run(args);

        assert_eq!(run.code, 2, "{args:?}: {}", run.stderr);
        assert_eq!(run.stdout, "");
        assert!(run.stderr.starts_with("error: "), "{}", run.stderr);
    }
}

#[test]
fn the_session_refuses_what_its_rules_forbid() {
    let trail = session();
    let key = create(&trail, &["-p", "APP", "-t", "Task"]);

    for (args, message) in [
        (
            vec!["task", "update", &key, "-s", "complete"],
            "A completed task needs a resolution",
        ),
        (vec!["task", "update", &key], "Nothing to update"),
        (
            vec!["task", "create", "-p", "NOPE", "-t", "x"],
            "No project has the key `NOPE`",
        ),
        (
            vec!["task", "create", "-p", "APP", "-t", "x", "-k", "subtask"],
            "A subtask needs a parent",
        ),
    ] {
        let run = trail.run(&args);

        assert_eq!(run.code, 1, "{args:?}: {}", run.stderr);
        assert_eq!(run.stdout, "");
        assert!(run.stderr.contains(message), "{args:?}: {}", run.stderr);
    }
}

#[test]
fn no_output_in_json_uses_null_for_a_value_that_does_not_exist() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let key = trail.json(&["task", "create", "-p", "APP", "-t", "Task"])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    trail.ok(&["task", "complete", &key, "--resolution", "DONE"]);
    trail.ok(&["task", "reopen", &key]);

    for args in [
        &["task", "show", &key][..],
        &["task", "list"],
        &["task", "history", &key],
        &["project", "show", "APP"],
        &["project", "list"],
    ] {
        let output = trail.json(args).to_string();
        assert!(!output.contains("null"), "{args:?}: {output}");
    }
    let history = trail.json(&["task", "history", &key]);
    assert!(
        history
            .as_array()
            .unwrap()
            .iter()
            .any(|change| change["unset"] == json!(["resolution"])),
        "{history}"
    );
}
