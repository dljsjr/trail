use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use trail_commands::{ReadCheck, TaskFiles};
use trail_file_manifest::{Hash, Manifest, WriteIntent};

use crate::{Checkout, modified, set_modified, store_view, task, text};

const PAGE: &str = "APP/APP-abcd.md";

fn checkout_with_task_files() -> (Checkout, PathBuf) {
    let mut checkout = Checkout::plain_git();
    checkout.write(&store_view(vec![task("APP-abcd", "abcd", "First")], vec![]));
    let page = checkout.tasks_dir().join(PAGE);
    (checkout, page)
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
    let (mut checkout, page) = checkout_with_task_files();
    let edited = format!("{}hand edit\n", fs::read_to_string(&page).unwrap());
    fs::write(&page, &edited).unwrap();
    checkout.restart();

    assert!(matches!(
        checkout.task_files.check_unchanged(None).unwrap(),
        ReadCheck::Changed
    ));
    assert_eq!(fs::read_to_string(&page).unwrap(), edited);
}

#[test]
fn a_file_without_frontmatter_is_detected_as_changed() {
    let (mut checkout, page) = checkout_with_task_files();
    fs::write(&page, "edited").unwrap();

    assert!(matches!(
        checkout.task_files.check_unchanged(None).unwrap(),
        ReadCheck::Changed
    ));
}

#[test]
fn an_edit_of_the_same_size_and_time_is_detected() {
    let (mut checkout, page) = checkout_with_task_files();
    let written = modified(&page);
    let bytes = fs::read_to_string(&page).unwrap();
    fs::write(&page, bytes.replace("First", "Fiest")).unwrap();
    set_modified(&page, written);

    assert!(matches!(
        checkout.task_files.check_unchanged(None).unwrap(),
        ReadCheck::Changed
    ));
}

#[test]
fn a_new_modification_time_on_the_same_bytes_is_not_an_edit() {
    let (mut checkout, page) = checkout_with_task_files();
    set_modified(
        &page,
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000),
    );

    checkout.task_files.check_unchanged(None).unwrap();
}

#[test]
fn a_deleted_file_does_not_stop_a_command() {
    let (mut checkout, page) = checkout_with_task_files();
    fs::remove_file(&page).unwrap();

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
        .write(&store_view(vec![moved], vec![]))
        .unwrap();

    assert!(checkout.read_file(PAGE).contains("title: Moved"));
}

#[test]
fn a_file_written_by_an_interrupted_write_is_not_a_hand_edit() {
    let (mut checkout, page) = checkout_with_task_files();
    let mut moved = task("APP-abcd", "abcd", "First");
    moved.fields.insert("title".parse().unwrap(), text("Moved"));
    let view = store_view(vec![moved], vec![]);
    let before = checkout.manifest().unwrap();
    checkout.write(&view);
    let written = Hash::of(fs::read(&page).unwrap().as_slice());
    checkout
        .manifest_file()
        .save(&Manifest {
            intent: Some(WriteIntent {
                tips: before.tips.clone(),
                files: [(PAGE.to_owned(), written)].into(),
            }),
            ..before
        })
        .unwrap();
    checkout.restart();

    checkout.task_files.check_unchanged(None).unwrap();
    checkout.task_files.write(&view).unwrap();

    let record = checkout.manifest().unwrap();
    assert_eq!(record.intent, None);
    assert_eq!(record.files[PAGE].hash, written);
}

#[test]
fn an_edit_of_a_file_that_only_an_interrupted_write_created_is_detected() {
    let (mut checkout, _) = checkout_with_task_files();
    let before = checkout.manifest().unwrap();
    let new_page = "APP/APP-bcde.md";
    checkout.write(&store_view(
        vec![
            task("APP-abcd", "abcd", "First"),
            task("APP-bcde", "bcde", "Second"),
        ],
        vec![],
    ));
    let written = Hash::of(
        fs::read(checkout.tasks_dir().join(new_page))
            .unwrap()
            .as_slice(),
    );
    checkout
        .manifest_file()
        .save(&Manifest {
            intent: Some(WriteIntent {
                tips: before.tips.clone(),
                files: [(new_page.to_owned(), written)].into(),
            }),
            ..before
        })
        .unwrap();
    let edited = checkout.tasks_dir().join(new_page);
    fs::write(&edited, "hand edit\n").unwrap();
    checkout.restart();

    assert!(matches!(
        checkout.task_files.check_unchanged(None).unwrap(),
        ReadCheck::Changed
    ));
}

const OTHER_PAGE: &str = "APP/APP-bcde.md";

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
fn a_file_edited_during_a_write_is_not_replaced_when_another_file_changes() {
    let mut checkout = checkout_with_two_task_files();
    checkout.task_files.check_unchanged(None).unwrap();
    let other = checkout.tasks_dir().join(OTHER_PAGE);
    let edited = format!("{}hand edit\n", fs::read_to_string(&other).unwrap());
    fs::write(&other, &edited).unwrap();
    let recorded = checkout.manifest().unwrap();

    checkout.task_files.write(&two_tasks("Moved")).unwrap();

    assert_eq!(fs::read_to_string(&other).unwrap(), edited);
    assert!(checkout.read_file(PAGE).contains("title: Moved"));
    let after = checkout.manifest().unwrap();
    assert_eq!(
        after.pinned[OTHER_PAGE]
            .base
            .as_ref()
            .map(|base| &base.rendered),
        Some(&recorded.tips)
    );
    assert_eq!(
        after.files[OTHER_PAGE].hash,
        recorded.files[OTHER_PAGE].hash
    );
}

#[test]
fn a_file_edited_during_a_write_is_not_removed() {
    let mut checkout = checkout_with_two_task_files();
    checkout.task_files.check_unchanged(None).unwrap();
    let other = checkout.tasks_dir().join(OTHER_PAGE);
    fs::write(&other, "hand edit\n").unwrap();

    checkout
        .task_files
        .write(&store_view(vec![task("APP-abcd", "abcd", "First")], vec![]))
        .unwrap();

    assert_eq!(fs::read_to_string(&other).unwrap(), "hand edit\n");
    assert!(checkout.manifest().unwrap().pinned.contains_key(OTHER_PAGE));
}

#[test]
fn the_next_command_detects_a_file_edited_during_a_write() {
    let mut checkout = checkout_with_two_task_files();
    checkout.task_files.check_unchanged(None).unwrap();
    let other = checkout.tasks_dir().join(OTHER_PAGE);
    fs::write(&other, "hand edit\n").unwrap();
    checkout.task_files.write(&two_tasks("Moved")).unwrap();
    checkout.restart();

    assert!(matches!(
        checkout.task_files.check_unchanged(None).unwrap(),
        ReadCheck::Changed
    ));
}
