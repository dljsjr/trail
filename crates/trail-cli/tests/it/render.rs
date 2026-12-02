use std::fs;

use crate::Trail;

#[test]
fn a_locked_write_imports_an_edit_before_its_own_change() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let created = trail.json(&["task", "create", "-p", "APP", "-t", "Original"]);
    let key = created["key"].as_str().unwrap();
    let page = trail.dir.join(format!(".trail/tasks/APP/{key}.md"));
    let original = fs::read_to_string(&page).unwrap();
    fs::write(
        &page,
        original.replace("title: Original", "title: Edited in the file"),
    )
    .unwrap();

    let updated = trail.json(&["task", "update", key, "--priority", "HIGH"]);

    assert_eq!(updated["title"], "Edited in the file");
    assert_eq!(updated["priority"], "HIGH");
    let history = trail.json(&["task", "history", key]);
    let history = history.as_array().unwrap();
    assert_eq!(history.len(), 3);
    assert_eq!(history[1]["source"], "manual_edit");
    assert_eq!(history[2]["source"], "command");
    assert_eq!(history[1]["author"], history[2]["author"]);
    assert!(fs::read_to_string(page).unwrap().contains("priority: HIGH"));
}

#[test]
fn show_imports_a_changed_task_file_before_printing_it() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let created = trail.json(&["task", "create", "-p", "APP", "-t", "Original"]);
    let key = created["key"].as_str().unwrap();
    let page = trail.dir.join(format!(".trail/tasks/APP/{key}.md"));
    let original = fs::read_to_string(&page).unwrap();
    fs::write(
        &page,
        original.replace("title: Original", "title: Edited on a read"),
    )
    .unwrap();

    assert_eq!(
        trail.json(&["task", "show", key])["title"],
        "Edited on a read"
    );
    let history = trail.json(&["task", "history", key]);
    assert_eq!(history.as_array().unwrap().len(), 2);
    assert_eq!(history[1]["source"], "manual_edit");
}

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
