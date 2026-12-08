use crate::Trail;

#[test]
fn show_prints_exact_markdown_for_a_task_id_without_a_working_tree() {
    let mut trail = Trail::default();
    trail.dir = trail.fixture.bare_repo("bare.git");
    trail.ok(&["init"]);
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let body = "# Notes\n\nCafé\n";
    let task = trail.json(&["task", "create", "-p", "APP", "-t", "First", "--desc", body]);

    let markdown = trail.ok(&["md", "show", task["id"].as_str().unwrap()]);

    // The checked task-create result supplies the timestamps; the rest is the task document.
    assert_eq!(
        markdown,
        format!(
            "---\ntitle: First\nproject: APP\nkind: TASK\nassignee: UNASSIGNED\npriority: MEDIUM\nreporter: Test User\nstatus: NOT STARTED\ncreated_at: {}\nupdated_at: {}\n---\n\n{body}\n",
            task["created_at"].as_str().unwrap(),
            task["updated_at"].as_str().unwrap()
        )
    );
}

#[test]
fn show_rejects_json_as_an_argument_error() {
    let trail = Trail::default();
    let run = trail.run(&["md", "show", "APP-1", "--format", "json"]);

    assert_eq!(run.code, 2, "{}", run.stderr);
    assert!(run.stdout.is_empty());
    assert!(
        run.stderr
            .contains("Markdown commands don't support `--format json`"),
        "{}",
        run.stderr
    );
}
