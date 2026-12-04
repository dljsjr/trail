use super::{history_length, new_task, repository};

#[test]
fn closing_a_parent_with_an_open_subtask_saves_neither_the_change_nor_a_new_identity() {
    let trail = repository();
    let (parent, file) = new_task(&trail, "Parent");
    let child = trail.json(&[
        "task", "create", "-p", "APP", "-t", "Child", "--parent", &parent,
    ])["key"]
        .as_str()
        .unwrap()
        .to_owned();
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
