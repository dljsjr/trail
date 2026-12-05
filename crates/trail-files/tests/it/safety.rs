//! What a write may destroy, and where it may reach.

use std::error::Error;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use trail_commands::{FileRefusal, ImportTaskFiles, ReadCheck, TaskFiles};
use trail_file_manifest::Hash;
use trail_schema::Schema;
use trail_views::{RuleConflict, RuleTask};

use crate::{Checkout, set_modified, store_view, task};

const TASK_FILE: &str = "APP/APP-abcd.md";

#[test]
fn import_preflight_refuses_an_occupied_task_directory_without_writing() {
    let checkout = Checkout::plain_git();
    let directory = checkout.tasks_dir();
    let ignore = directory.join(".gitignore");
    let legacy_bytes = "index.toon\n.tmp/\n.trail.lock\n";
    fs::create_dir_all(&directory).unwrap();
    fs::write(&ignore, legacy_bytes).unwrap();

    assert_eq!(
        checkout.task_files.import_obstacle().unwrap(),
        Some(directory)
    );
    assert_eq!(fs::read_to_string(ignore).unwrap(), legacy_bytes);
    assert!(checkout.manifest().is_none());
}

#[test]
fn import_preflight_refuses_a_link_in_the_task_directory_path() {
    for relative in [".trail", ".trail/tasks"] {
        let checkout = Checkout::plain_git();
        let outside = checkout.fixture.root().join("outside");
        let link = checkout.root.join(relative);
        fs::create_dir(&outside).unwrap();
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink(&outside, &link).unwrap();

        assert_eq!(checkout.task_files.import_obstacle().unwrap(), Some(link));
        assert_eq!(fs::read_dir(outside).unwrap().count(), 0);
    }
}

#[test]
fn import_materialization_leaves_a_late_legacy_checkout_in_place() {
    let checkout = Checkout::plain_git();
    assert_eq!(checkout.task_files.import_obstacle().unwrap(), None);
    let file = checkout.tasks_dir().join("APP/PROJECT.md");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, b"legacy project data\n").unwrap();
    let view = store_view(vec![], vec![crate::project("APP", "p")]);

    let result = checkout.task_files.write_import(&view);

    assert_eq!(fs::read(file).unwrap(), b"legacy project data\n");
    assert!(result.is_err());
    assert!(!checkout.exists(".gitignore"));
    assert!(checkout.manifest().is_none());
}

#[test]
fn import_materialization_records_new_task_files_in_the_manifest() {
    let checkout = Checkout::plain_git();
    let view = store_view(vec![task("APP-abcd", "abcd", "Imported")], vec![]);

    checkout.task_files.write_import(&view).unwrap();

    let manifest = checkout.manifest().unwrap();
    assert_eq!(manifest.tip, view.tip);
    assert!(manifest.intended.is_empty());
    assert!(manifest.files.contains_key(TASK_FILE));
    assert!(checkout.read_file(TASK_FILE).contains("title: Imported\n"));
    assert_eq!(checkout.read_file(".gitignore"), "*\n");
}

fn checkout_with_task_files() -> (Checkout, PathBuf) {
    let mut checkout = Checkout::plain_git();
    checkout.write(&store_view(vec![task("APP-abcd", "abcd", "First")], vec![]));
    let path = checkout.tasks_dir().join(TASK_FILE);
    (checkout, path)
}

fn moved() -> trail_views::StoreView {
    let mut task = task("APP-abcd", "abcd", "First");
    task.title = "Moved".parse().unwrap();
    store_view(vec![task], vec![])
}

fn chain(error: &(dyn Error + 'static)) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

/// Moves `path` out of the task directory and puts a symbolic link in its
/// place. Returns where it went.
fn replace_with_a_link(checkout: &Checkout, path: &str) -> PathBuf {
    let outside = checkout.fixture.root().join("outside");
    fs::rename(checkout.tasks_dir().join(path), &outside).unwrap();
    symlink(&outside, checkout.tasks_dir().join(path)).unwrap();
    outside
}

#[test]
fn a_write_does_not_go_through_a_symbolic_link() {
    for linked in ["APP", TASK_FILE] {
        let (mut checkout, path) = checkout_with_task_files();
        let before = fs::read(&path).unwrap();
        let outside = replace_with_a_link(&checkout, linked);

        let error = checkout.task_files.write(&moved(), Vec::new()).unwrap_err();

        let link = checkout.tasks_dir().join(linked);
        assert!(
            chain(&error).contains(&format!("symbolic link: {}", link.display())),
            "{}",
            chain(&error)
        );
        let target = if outside.is_dir() {
            outside.join("APP-abcd.md")
        } else {
            outside
        };
        assert_eq!(fs::read(target).unwrap(), before, "{linked}");
    }
}

#[test]
fn a_read_does_not_go_through_a_symbolic_link() {
    for linked in ["APP", TASK_FILE] {
        let (mut checkout, _) = checkout_with_task_files();
        replace_with_a_link(&checkout, linked);

        let error = checkout.task_files.check_unchanged(None).unwrap_err();

        assert!(chain(&error).contains("symbolic link"), "{}", chain(&error));
    }
}

#[test]
fn rejected_copies_do_not_go_through_a_symbolic_link() {
    let (mut checkout, path) = checkout_with_task_files();
    let outside = checkout.fixture.root().join("outside");
    fs::create_dir(&outside).unwrap();
    symlink(&outside, checkout.tasks_dir().join(".rejected")).unwrap();
    fs::write(&path, "hand edit\n").unwrap();

    checkout.task_files.write(&moved(), Vec::new()).unwrap_err();

    assert_eq!(fs::read_dir(outside).unwrap().count(), 0);
    assert_eq!(fs::read_to_string(path).unwrap(), "hand edit\n");
}

#[test]
fn an_edit_that_keeps_the_size_and_time_is_saved_before_the_file_is_replaced() {
    let (mut checkout, path) = checkout_with_task_files();
    let long_ago = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    set_modified(&path, long_ago);
    let mut manifest = checkout.manifest().unwrap();
    let entry = manifest.files.get_mut(TASK_FILE).unwrap();
    entry.mtime_ns = long_ago.duration_since(UNIX_EPOCH).unwrap().as_nanos();
    entry.racy = false;
    checkout.manifest_file().save(&manifest).unwrap();
    let edited = fs::read_to_string(&path).unwrap().replace("First", "Fiest");
    fs::write(&path, &edited).unwrap();
    set_modified(&path, long_ago);

    let aside = checkout.write(&moved());

    assert_eq!(fs::read_to_string(&aside[0].saved).unwrap(), edited);
}

#[test]
fn adding_a_rule_note_saves_a_late_edit_before_replacing_the_file() {
    let mut checkout = Checkout::plain_git();
    let schema = Schema::format_1();
    let mut parent = task("APP-abcd", "abcd", "First");
    parent.status = schema.closed_status().clone();
    parent.resolution = Some(schema.parse_task_resolution("DONE").unwrap());
    checkout.write(&store_view(vec![parent.clone()], vec![]));
    let original = checkout.read_file(TASK_FILE);
    assert!(matches!(
        checkout.task_files.check_unchanged(None).unwrap(),
        ReadCheck::Unchanged
    ));
    let edited = original.replace("title: First\n", "title: Late edit\n");
    assert_ne!(edited, original);
    fs::write(checkout.tasks_dir().join(TASK_FILE), &edited).unwrap();
    parent.rule_conflicts.push(RuleConflict::OpenSubtask {
        parent: RuleTask {
            id: parent.id,
            key: parent.key.clone(),
        },
        subtask: RuleTask {
            id: crate::id("bcde"),
            key: "APP-bcde".into(),
        },
    });

    let aside = checkout
        .task_files
        .write(&store_view(vec![parent], vec![]), Vec::new())
        .unwrap();

    let [aside] = aside.as_slice() else {
        panic!("expected one file saved aside");
    };
    assert!(matches!(aside.reason, FileRefusal::LateEdit));
    assert_eq!(fs::read(&aside.saved).unwrap(), edited.as_bytes());
    let written = checkout.read_file(TASK_FILE);
    assert!(written.contains("title: First\n"));
    assert!(written.contains("# Task `APP-abcd` is complete while subtask `APP-bcde` is open."));
    let manifest = checkout.manifest().unwrap();
    assert!(manifest.intended.is_empty());
    assert_eq!(manifest.files[TASK_FILE].hash, Hash::of(written.as_bytes()));
}
