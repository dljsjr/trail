//! Hand edits that Trail can't import.

use std::{
    fs,
    path::{Path, PathBuf},
};

use trail_file_manifest::ManifestFile;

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
             Hint: The task file shows the stored values again. Your edited file is saved in {}.\n",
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
fn a_key_outside_the_file_types_schema_is_rejected_without_writing_a_change() {
    for project in [false, true] {
        let trail = repository();
        let (key, path) = new_task(&trail, "First");
        let (path, original_line, field, show) = if project {
            (
                trail.dir.join(".trail/tasks/APP/PROJECT.md"),
                "name: App\n",
                "title",
                ["project", "show", "APP"],
            )
        } else {
            (path, "title: First\n", "memo", ["task", "show", &key])
        };
        let written = fs::read_to_string(&path).unwrap();
        let edited = replace(
            &path,
            original_line,
            &format!("{original_line}{field}: Added\n"),
        );
        let refs = || trail.git(&["for-each-ref", "refs/trail/"]);
        let before = refs();

        let run = trail.run(&show);

        assert_eq!(run.code, 1, "{show:?}: {}", run.stderr);
        assert!(run.stdout.is_empty());
        assert!(
            run.stderr
                .contains(&format!("Caused by: Unknown field `{field}`")),
            "{}",
            run.stderr
        );
        let [saved] = saved_copies(&trail).try_into().unwrap();
        assert!(run.stderr.contains(&format!(
            "Your edited file is saved in {}.",
            saved.display()
        )));
        assert_eq!(fs::read_to_string(saved).unwrap(), edited);
        assert_eq!(fs::read_to_string(&path).unwrap(), written);
        assert_eq!(refs(), before);
        trail.ok(&show);
    }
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
    fs::remove_dir_all(trail.dir.join(".git/trail/files")).unwrap();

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

fn manifest_file(trail: &Trail) -> ManifestFile {
    ManifestFile::for_working_tree(&trail.dir.join(".git"), &trail.dir)
}

#[test]
fn an_unreadable_manifest_adopts_equal_files_and_rejects_differing_ones() {
    let trail = repository();
    let (_, path) = new_task(&trail, "First");
    let (_, untouched) = new_task(&trail, "Second");
    fs::write(manifest_file(&trail).path(), "garbage").unwrap();
    let edited = replace(&path, "title: First", "title: Unexplained");

    let run = trail.run(&["task", "list"]);

    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(
        !run.stderr.contains(&untouched.display().to_string()),
        "{}",
        run.stderr
    );
    let [saved] = saved_copies(&trail).try_into().unwrap();
    assert_eq!(fs::read_to_string(saved).unwrap(), edited);
    assert!(manifest_file(&trail).load().unwrap().is_some());
    trail.ok(&["task", "list"]);
}

#[test]
fn a_manifest_that_names_a_missing_commit_is_not_used() {
    let trail = repository();
    let (key, path) = new_task(&trail, "First");
    let manifest = manifest_file(&trail);
    let mut recorded = manifest.load().unwrap().unwrap();
    recorded.tips.tasks = Some([0xff; 20].into());
    manifest.save(&recorded).unwrap();
    let edited = replace(&path, "title: First", "title: Unexplained");

    let run = trail.run(&["task", "update", &key, "--priority", "HIGH"]);

    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(
        run.stderr
            .contains("Trail doesn't have a record of what this file showed before the edit"),
        "{}",
        run.stderr
    );
    let [saved] = saved_copies(&trail).try_into().unwrap();
    assert_eq!(fs::read_to_string(saved).unwrap(), edited);
    assert_ne!(
        manifest.load().unwrap().unwrap().tips.tasks,
        Some([0xff; 20].into())
    );
    trail.ok(&["task", "update", &key, "--priority", "HIGH"]);
}

#[test]
fn a_recorded_commit_that_is_damaged_stops_the_command() {
    let trail = repository();
    let (key, path) = new_task(&trail, "First");
    let manifest = manifest_file(&trail);
    let mut recorded = manifest.load().unwrap().unwrap();
    let damaged = "ee".repeat(20);
    let directory = trail.dir.join(".git/objects/ee");
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join(&damaged[2..]), "not an object").unwrap();
    recorded.tips.tasks = Some(damaged.parse().unwrap());
    manifest.save(&recorded).unwrap();
    let edited = replace(&path, "title: First", "title: Unexplained");

    let run = trail.run(&["task", "update", &key, "--priority", "HIGH"]);

    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(run.stderr.contains(&damaged), "{}", run.stderr);
    assert_eq!(saved_copies(&trail), Vec::<PathBuf>::new());
    assert_eq!(fs::read_to_string(&path).unwrap(), edited);
    assert_eq!(
        manifest.load().unwrap().unwrap().tips.tasks,
        recorded.tips.tasks
    );
}

#[test]
fn a_manifest_that_names_a_path_outside_the_task_directory_is_not_followed() {
    let trail = repository();
    let (key, path) = new_task(&trail, "First");
    let victim = trail.fixture.root().join("victim.md");
    for outside in ["../../../victim.md", victim.to_str().unwrap()] {
        let contents = fs::read(&path).unwrap();
        fs::write(&victim, &contents).unwrap();
        let manifest = manifest_file(&trail);
        let recorded = fs::read_to_string(manifest.path()).unwrap();
        let named = format!("APP/{key}.md");
        assert!(recorded.contains(&named), "{recorded}");
        fs::write(manifest.path(), recorded.replace(&named, outside)).unwrap();

        trail.ok(&["task", "create", "-p", "APP", "-t", "Another"]);

        assert_eq!(fs::read(&victim).unwrap(), contents, "{outside}");
    }
}

#[test]
fn a_whole_value_of_null_is_refused_with_how_to_say_what_was_meant() {
    let trail = repository();
    for (line, key, hint) in [
        (
            "title: ~",
            "title",
            "If you meant that text, quote it, such as `\"~\"`. To remove a field that can be left out, delete its line.",
        ),
        (
            "title: Second\ndepends_on:",
            "depends_on",
            "To remove these relations, delete the line or write `[]`.",
        ),
    ] {
        let (_, path) = new_task(&trail, "Second");
        replace(&path, "title: Second", line);

        let run = trail.run(&["task", "list"]);

        assert_eq!(run.code, 1, "{line}: {}", run.stdout);
        let number = if key == "title" { 2 } else { 3 };
        let expected = format!(
            "Caused by: Field `{key}` on line {number} has no value\nHint: {hint}\nHint: The task file shows the stored values again."
        );
        assert!(run.stderr.contains(&expected), "{line}: {}", run.stderr);
    }
}

#[test]
fn a_comment_in_a_title_line_follows_yaml() {
    let trail = repository();
    let (key, path) = new_task(&trail, "First");
    replace(&path, "title: First", "title: Fix crash #12");

    let shown = trail.json(&["task", "show", &key]);

    assert_eq!(shown["title"], "Fix crash");
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("title: Fix crash\n")
    );
}
