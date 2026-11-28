use std::fs;

use crate::Trail;

#[test]
fn creating_a_task_renders_its_page_in_the_discovered_working_tree() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    fs::create_dir(trail.dir.join("sub")).unwrap();

    let result = trail.run_in(
        trail.fixture.root(),
        &[
            "-C", "repo/sub", "-f", "json", "task", "create", "-p", "APP", "-t", "Rendered",
        ],
    );

    assert_eq!(result.code, 0, "{}", result.stderr);
    assert_eq!(result.stderr, "");
    let task: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    let key = task["key"].as_str().unwrap();
    let tasks = trail.dir.join(".trail/tasks");
    let page = fs::read_to_string(tasks.join("APP").join(format!("{key}.md"))).unwrap();
    assert!(page.contains("\ntitle: Rendered\n"), "{page}");
    assert_eq!(fs::read_to_string(tasks.join(".gitignore")).unwrap(), "*\n");
}
