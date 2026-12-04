//! Hand edits that Trail can't import.

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::Trail;

fn repository() -> Trail {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    trail
}

fn new_task(trail: &Trail, title: &str) -> (String, PathBuf) {
    let key = trail.json(&["task", "create", "-p", "APP", "-t", title])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = trail.dir.join(format!(".trail/tasks/APP/{key}.md"));
    (key, path)
}

fn replace(path: &Path, from: &str, to: &str) -> String {
    let text = fs::read_to_string(path).unwrap();
    let edited = text.replacen(from, to, 1);
    assert_ne!(edited, text, "{from:?} isn't in {}", path.display());
    fs::write(path, &edited).unwrap();
    edited
}

/// The saved copies of rejected files, by file name.
pub fn saved_copies(trail: &Trail) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(trail.dir.join(".trail/tasks/.rejected")) else {
        return Vec::new();
    };
    let mut copies: Vec<_> = entries.map(|entry| entry.unwrap().path()).collect();
    copies.sort();
    copies
}

fn history_length(trail: &Trail, key: &str) -> usize {
    trail
        .json(&["task", "history", key])
        .as_array()
        .unwrap()
        .len()
}

#[test]
fn a_file_that_cant_be_parsed_is_saved_aside_restored_and_fails_the_command() {
    let trail = repository();
    let (key, path) = new_task(&trail, "First");
    let written = fs::read_to_string(&path).unwrap();
    fs::write(&path, "invalid page").unwrap();

    let run = trail.run(&["task", "update", &key, "--priority", "HIGH"]);

    assert_eq!(run.code, 1, "{}", run.stderr);
    assert_eq!(run.stdout, "");
    let [saved] = saved_copies(&trail).try_into().unwrap();
    assert_eq!(
        run.stderr,
        format!(
            "Error: Couldn't import an edit to a task file: {}\n\
             Caused by: The file doesn't start with a `---` line\n\
             Hint: Your edited file is saved in {}, and the task file shows the stored values again.\n",
            path.display(),
            saved.display()
        )
    );
    let name = saved.file_name().unwrap().to_str().unwrap();
    assert!(
        name.starts_with(&format!("{key}.")) && name.ends_with(".md"),
        "{name}"
    );
    assert_eq!(fs::read_to_string(&saved).unwrap(), "invalid page");
    assert_eq!(fs::read_to_string(&path).unwrap(), written);
    assert_eq!(history_length(&trail, &key), 1);
    assert_eq!(trail.json(&["task", "show", &key])["priority"], "MEDIUM");

    trail.ok(&["task", "update", &key, "--priority", "HIGH"]);
}

#[test]
fn a_read_rejects_a_whole_file_that_holds_a_refused_value() {
    let trail = repository();
    let (key, path) = new_task(&trail, "First");
    let written = fs::read_to_string(&path).unwrap();
    replace(&path, "title: First", "title: Edited");
    let edited = replace(&path, "priority: MEDIUM", "priority: URGENT");

    let run = trail.run(&["task", "show", &key]);

    assert_eq!(run.code, 1, "{}", run.stderr);
    assert_eq!(run.stdout, "");
    assert!(run.stderr.contains("field `priority`"), "{}", run.stderr);
    let [saved] = saved_copies(&trail).try_into().unwrap();
    assert_eq!(fs::read_to_string(saved).unwrap(), edited);
    assert_eq!(fs::read_to_string(&path).unwrap(), written);
    assert_eq!(trail.json(&["task", "show", &key])["title"], "First");
    assert_eq!(history_length(&trail, &key), 1);
}

#[test]
fn a_hand_edit_that_a_rule_refuses_is_rejected() {
    let trail = repository();
    let (key, path) = new_task(&trail, "First");
    let written = fs::read_to_string(&path).unwrap();
    replace(&path, "status: NOT STARTED", "status: COMPLETE");

    let run = trail.run(&["task", "list"]);

    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(
        run.stderr.contains("A completed task needs a resolution"),
        "{}",
        run.stderr
    );
    assert_eq!(saved_copies(&trail).len(), 1);
    assert_eq!(fs::read_to_string(&path).unwrap(), written);
    assert_eq!(history_length(&trail, &key), 1);
    trail.ok(&["task", "list"]);
}

#[test]
fn valid_edits_import_beside_rejected_files_which_are_all_named() {
    let trail = repository();
    trail.ok(&["project", "create", "OPS", "--name", "Operations"]);
    let (key, path) = new_task(&trail, "First");
    replace(&path, "title: First", "title: Kept");
    let projects =
        ["APP", "OPS"].map(|key| trail.dir.join(format!(".trail/tasks/{key}/PROJECT.md")));
    let written = projects
        .clone()
        .map(|path| fs::read_to_string(path).unwrap());
    fs::write(&projects[0], "bad APP").unwrap();
    fs::write(&projects[1], "bad OPS").unwrap();

    let run = trail.run(&["project", "list"]);

    assert_eq!(run.code, 1, "{}", run.stderr);
    assert_eq!(run.stdout, "");
    let copies = saved_copies(&trail);
    assert_eq!(copies.len(), 2, "{copies:?}");
    let mut saved: Vec<_> = copies
        .iter()
        .map(|copy| fs::read_to_string(copy).unwrap())
        .collect();
    saved.sort();
    assert_eq!(saved, ["bad APP", "bad OPS"]);
    for (path, written) in projects.iter().zip(written) {
        assert!(
            run.stderr.contains(&format!(
                "Error: Couldn't import an edit to a task file: {}\n",
                path.display()
            )),
            "{}",
            run.stderr
        );
        assert_eq!(fs::read_to_string(path).unwrap(), written);
    }
    for copy in copies {
        assert!(
            run.stderr.contains(&copy.display().to_string()),
            "{}",
            run.stderr
        );
    }
    assert_eq!(trail.json(&["task", "show", &key])["title"], "Kept");
}

#[test]
fn without_a_manifest_equal_files_are_adopted_and_differing_ones_rejected() {
    let trail = repository();
    let (first, path) = new_task(&trail, "First");
    let (_, untouched) = new_task(&trail, "Second");
    let written = fs::read_to_string(&path).unwrap();
    let edited = replace(&path, "title: First", "title: Unexplained");
    fs::remove_dir_all(trail.dir.join(".git/trail/render")).unwrap();

    let run = trail.run(&["task", "list"]);

    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(
        run.stderr
            .contains("Trail doesn't have a record of what this file showed before the edit"),
        "{}",
        run.stderr
    );
    assert!(
        !run.stderr.contains(&untouched.display().to_string()),
        "{}",
        run.stderr
    );
    let [saved] = saved_copies(&trail).try_into().unwrap();
    assert_eq!(fs::read_to_string(saved).unwrap(), edited);
    assert_eq!(fs::read_to_string(&path).unwrap(), written);
    assert_eq!(history_length(&trail, &first), 1);
    trail.ok(&["task", "list"]);
}
