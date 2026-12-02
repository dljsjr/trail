use std::{fs, path::PathBuf};

use trail_render_record::{Intent, Record, RecordFile};

use crate::Trail;

fn task_page(title: &str) -> (Trail, String, PathBuf) {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let key = trail.json(&["task", "create", "-p", "APP", "-t", title])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = trail.dir.join(format!(".trail/tasks/APP/{key}.md"));
    (trail, key, path)
}

#[test]
fn an_edit_after_an_interrupted_render_uses_both_recorded_renderings() {
    let (trail, key, path) = task_page("Original");
    let record = RecordFile::for_working_tree(&trail.dir.join(".git"), &trail.dir);
    let first = record.load().unwrap().unwrap();
    trail.ok(&[
        "task",
        "update",
        &key,
        "--title",
        "Written by interrupted render",
    ]);
    let second = record.load().unwrap().unwrap();
    let second_page = fs::read_to_string(&path).unwrap();
    trail.ok(&["task", "update", &key, "--title", "Current tip"]);
    let relative = format!("APP/{key}.md");
    record
        .save(&Record {
            intent: Some(Intent {
                tips: second.tips,
                files: [(relative.clone(), second.files[&relative].hash)].into(),
            }),
            ..first
        })
        .unwrap();
    fs::write(&path, format!("{second_page}\nA hand-edited body\n")).unwrap();

    let shown = trail.json(&["task", "show", &key]);

    assert_eq!(shown["title"], "Current tip");
    assert_eq!(shown["body"], "A hand-edited body");
    let history = trail.json(&["task", "history", &key]);
    let history = history.as_array().unwrap();
    assert_eq!(
        history
            .iter()
            .filter(|change| change["source"] == "manual_edit")
            .count(),
        1
    );
}

#[test]
fn the_first_import_without_a_local_identity_records_both_writes_in_the_index() {
    let (trail, key, page) = task_page("Task");
    let old_identity = trail.git(&["config", "trail.identity"]);
    trail.git(&["config", "--unset", "trail.identity"]);
    let original = fs::read_to_string(&page).unwrap();
    fs::write(&page, original.replace("title: Task", "title: Edited")).unwrap();

    let history = trail.json(&["task", "history", &key]);

    let identity = trail.git(&["config", "trail.identity"]);
    assert_ne!(identity, old_identity);
    let edited = &history[1];
    assert_eq!(edited["author"]["id"], identity);
    assert_eq!(edited["source"], "manual_edit");
    let tasks_tip = trail.git(&["rev-parse", "refs/trail/tasks"]);
    let identities_tip = trail.git(&["rev-parse", "refs/trail/identities"]);
    let index = fs::read_to_string(trail.dir.join(".git/trail/opindex")).unwrap();
    assert!(
        index
            .lines()
            .any(|line| line == format!("I {} {tasks_tip}", edited["id"].as_str().unwrap()))
    );
    let identity_line = format!("T identity {identities_tip}");
    let task_line = format!("T task {tasks_tip}");
    assert!(index.find(&identity_line).unwrap() < index.find(&task_line).unwrap());
}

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
