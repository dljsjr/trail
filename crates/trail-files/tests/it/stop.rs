use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use trail_commands::{ReadCheck, TaskFiles};
use trail_file_manifest::{Hash, Manifest, WriteIntent};

use crate::{Checkout, modified, set_modified, store_view, task, text};

const TASK_FILE: &str = "APP/APP-abcd.md";

fn checkout_with_task_files() -> (Checkout, PathBuf) {
    let mut checkout = Checkout::plain_git();
    checkout.write(&store_view(vec![task("APP-abcd", "abcd", "First")], vec![]));
    let path = checkout.tasks_dir().join(TASK_FILE);
    (checkout, path)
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

#[test]
fn an_appended_line_marks_a_task_file_changed() {
    let (mut checkout, path) = checkout_with_task_files();
    let edited = format!("{}hand edit\n", fs::read_to_string(&path).unwrap());
    fs::write(&path, &edited).unwrap();
    checkout.restart();

    assert!(matches!(
        checkout.task_files.check_unchanged(None).unwrap(),
        ReadCheck::Changed
    ));
    assert_eq!(fs::read_to_string(&path).unwrap(), edited);
}

#[test]
fn a_file_without_frontmatter_is_detected_as_changed() {
    let (mut checkout, path) = checkout_with_task_files();
    fs::write(&path, "edited").unwrap();

    assert!(matches!(
        checkout.task_files.check_unchanged(None).unwrap(),
        ReadCheck::Changed
    ));
}

#[test]
fn an_edit_of_the_same_size_and_time_is_detected() {
    let (mut checkout, path) = checkout_with_task_files();
    let written = modified(&path);
    let bytes = fs::read_to_string(&path).unwrap();
    fs::write(&path, bytes.replace("First", "Fiest")).unwrap();
    set_modified(&path, written);

    assert!(matches!(
        checkout.task_files.check_unchanged(None).unwrap(),
        ReadCheck::Changed
    ));
}

#[test]
fn a_new_modification_time_on_the_same_bytes_is_not_an_edit() {
    let (mut checkout, path) = checkout_with_task_files();
    set_modified(
        &path,
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000),
    );

    checkout.task_files.check_unchanged(None).unwrap();
}

#[test]
fn a_deleted_file_does_not_stop_a_command() {
    let (mut checkout, path) = checkout_with_task_files();
    fs::remove_file(&path).unwrap();

    checkout.task_files.check_unchanged(None).unwrap();
}

#[test]
fn a_damaged_record_stops_a_command_and_names_the_record() {
    let (mut checkout, _) = checkout_with_task_files();
    let record = checkout.manifest_file();
    fs::write(record.path(), "garbage").unwrap();

    let error = checkout.task_files.check_unchanged(None).unwrap_err();

    assert!(
        chain(error.as_ref()).contains(record.path().to_str().unwrap()),
        "{error}"
    );
}

#[test]
fn the_next_command_writes_files_after_an_unrecorded_ref_move() {
    let (mut checkout, _) = checkout_with_task_files();
    let mut moved = task("APP-abcd", "abcd", "First");
    moved.fields.insert("title".parse().unwrap(), text("Moved"));
    checkout.restart();

    checkout.task_files.check_unchanged(None).unwrap();
    checkout
        .task_files
        .write(&store_view(vec![moved], vec![]), &[])
        .unwrap();

    assert!(checkout.read_file(TASK_FILE).contains("title: Moved"));
}

#[test]
fn a_file_written_by_an_interrupted_write_is_not_a_hand_edit() {
    let (mut checkout, path) = checkout_with_task_files();
    let mut moved = task("APP-abcd", "abcd", "First");
    moved.fields.insert("title".parse().unwrap(), text("Moved"));
    let view = store_view(vec![moved], vec![]);
    let before = checkout.manifest().unwrap();
    checkout.write(&view);
    let written = Hash::of(fs::read(&path).unwrap().as_slice());
    checkout
        .manifest_file()
        .save(&Manifest {
            intent: Some(WriteIntent {
                tips: before.tips,
                files: [(TASK_FILE.to_owned(), written)].into(),
            }),
            ..before
        })
        .unwrap();
    checkout.restart();

    checkout.task_files.check_unchanged(None).unwrap();
    checkout.task_files.write(&view, &[]).unwrap();

    let record = checkout.manifest().unwrap();
    assert_eq!(record.intent, None);
    assert_eq!(record.files[TASK_FILE].hash, written);
}

#[test]
fn an_edit_of_a_file_that_only_an_interrupted_write_created_is_detected() {
    let (mut checkout, _) = checkout_with_task_files();
    let before = checkout.manifest().unwrap();
    let new_file = "APP/APP-bcde.md";
    checkout.write(&store_view(
        vec![
            task("APP-abcd", "abcd", "First"),
            task("APP-bcde", "bcde", "Second"),
        ],
        vec![],
    ));
    let written = Hash::of(
        fs::read(checkout.tasks_dir().join(new_file))
            .unwrap()
            .as_slice(),
    );
    checkout
        .manifest_file()
        .save(&Manifest {
            intent: Some(WriteIntent {
                tips: before.tips,
                files: [(new_file.to_owned(), written)].into(),
            }),
            ..before
        })
        .unwrap();
    let edited = checkout.tasks_dir().join(new_file);
    fs::write(&edited, "hand edit\n").unwrap();
    checkout.restart();

    assert!(matches!(
        checkout.task_files.check_unchanged(None).unwrap(),
        ReadCheck::Changed
    ));
}

const OTHER_TASK_FILE: &str = "APP/APP-bcde.md";

fn two_tasks(first_title: &str) -> trail_commands::StoreView {
    let mut first = task("APP-abcd", "abcd", "First");
    first
        .fields
        .insert("title".parse().unwrap(), text(first_title));
    store_view(vec![first, task("APP-bcde", "bcde", "Second")], vec![])
}

fn checkout_with_two_task_files() -> Checkout {
    let mut checkout = Checkout::plain_git();
    checkout.write(&two_tasks("First"));
    checkout
}

#[test]
fn a_file_edited_during_a_write_stays_when_its_contents_do_not_change() {
    let mut checkout = checkout_with_two_task_files();
    checkout.task_files.check_unchanged(None).unwrap();
    let other = checkout.tasks_dir().join(OTHER_TASK_FILE);
    let edited = format!("{}hand edit\n", fs::read_to_string(&other).unwrap());
    fs::write(&other, &edited).unwrap();
    let recorded = checkout.manifest().unwrap();

    let aside = checkout.task_files.write(&two_tasks("Moved"), &[]).unwrap();

    assert!(aside.is_empty());
    assert_eq!(fs::read_to_string(&other).unwrap(), edited);
    assert!(checkout.read_file(TASK_FILE).contains("title: Moved"));
    assert_eq!(
        checkout.manifest().unwrap().files[OTHER_TASK_FILE].hash,
        recorded.files[OTHER_TASK_FILE].hash
    );
    checkout.restart();
    assert!(matches!(
        checkout.task_files.check_unchanged(None).unwrap(),
        ReadCheck::Changed
    ));
}

#[test]
fn a_file_edited_during_a_write_is_saved_aside_before_it_is_replaced() {
    let mut checkout = checkout_with_two_task_files();
    checkout.task_files.check_unchanged(None).unwrap();
    let path = checkout.tasks_dir().join(TASK_FILE);
    fs::write(&path, "hand edit\n").unwrap();

    let aside = checkout.task_files.write(&two_tasks("Moved"), &[]).unwrap();

    let [aside] = aside.as_slice() else {
        panic!("expected one saved file");
    };
    assert_eq!(aside.path, path);
    assert_eq!(fs::read_to_string(&aside.saved).unwrap(), "hand edit\n");
    assert!(checkout.read_file(TASK_FILE).contains("title: Moved"));
}

#[test]
fn a_file_edited_during_a_write_is_saved_aside_before_it_is_removed() {
    let mut checkout = checkout_with_two_task_files();
    checkout.task_files.check_unchanged(None).unwrap();
    let other = checkout.tasks_dir().join(OTHER_TASK_FILE);
    fs::write(&other, "hand edit\n").unwrap();

    let aside = checkout
        .task_files
        .write(
            &store_view(vec![task("APP-abcd", "abcd", "First")], vec![]),
            &[],
        )
        .unwrap();

    assert_eq!(fs::read_to_string(&aside[0].saved).unwrap(), "hand edit\n");
    assert!(!other.exists());
}

#[test]
fn a_rejected_file_that_trail_no_longer_writes_is_removed_after_saving() {
    let mut checkout = checkout_with_two_task_files();
    let other = checkout.tasks_dir().join(OTHER_TASK_FILE);
    fs::write(&other, "hand edit\n").unwrap();

    let aside = checkout.reject(
        &store_view(vec![task("APP-abcd", "abcd", "First")], vec![]),
        OTHER_TASK_FILE,
    );

    let [aside] = aside.as_slice() else {
        panic!("expected one saved file");
    };
    assert_eq!(fs::read_to_string(&aside.saved).unwrap(), "hand edit\n");
    assert!(!other.exists());
}
