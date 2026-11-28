use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use trail_board::BoardRenderer;
use trail_render_record::{Hash, Intent, Record};

use crate::{Checkout, board, modified, set_modified, task, text};

const PAGE: &str = "APP/APP-abcd.md";

fn rendered_checkout() -> (Checkout, PathBuf) {
    let mut checkout = Checkout::plain_git();
    checkout.render(&board(vec![task("APP-abcd", "abcd", "First")], vec![]));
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
fn an_appended_line_stops_a_write_before_it_and_names_the_file() {
    let (mut checkout, page) = rendered_checkout();
    let edited = format!("{}hand edit\n", fs::read_to_string(&page).unwrap());
    fs::write(&page, &edited).unwrap();
    checkout.restart();

    let error = checkout.renderer.before_write().unwrap_err();

    assert!(
        error.to_string().contains(page.to_str().unwrap()),
        "{error}"
    );
    assert_eq!(fs::read_to_string(&page).unwrap(), edited);
}

#[test]
fn an_appended_line_stops_a_read_too() {
    let (mut checkout, page) = rendered_checkout();
    fs::write(&page, "edited").unwrap();

    let error = checkout.renderer.before_read().unwrap_err();

    assert!(
        error.to_string().contains(page.to_str().unwrap()),
        "{error}"
    );
}

#[test]
fn an_edit_of_the_same_size_and_time_stops_a_command() {
    let (mut checkout, page) = rendered_checkout();
    let written = modified(&page);
    let bytes = fs::read_to_string(&page).unwrap();
    fs::write(&page, bytes.replace("First", "Fiest")).unwrap();
    set_modified(&page, written);

    let error = checkout.renderer.before_write().unwrap_err();

    assert!(
        error.to_string().contains(page.to_str().unwrap()),
        "{error}"
    );
}

#[test]
fn a_new_modification_time_on_the_same_bytes_is_not_an_edit() {
    let (mut checkout, page) = rendered_checkout();
    set_modified(
        &page,
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000),
    );

    checkout.renderer.before_write().unwrap();
}

#[test]
fn a_deleted_file_does_not_stop_a_command() {
    let (mut checkout, page) = rendered_checkout();
    fs::remove_file(&page).unwrap();

    checkout.renderer.before_write().unwrap();
}

#[test]
fn a_damaged_record_stops_a_command_and_names_the_record() {
    let (mut checkout, _) = rendered_checkout();
    let record = checkout.record_file();
    fs::write(record.path(), "garbage").unwrap();

    let error = checkout.renderer.before_write().unwrap_err();

    assert!(
        chain(error.as_ref()).contains(record.path().to_str().unwrap()),
        "{error}"
    );
}

#[test]
fn the_next_command_renders_a_ref_move_whose_record_was_never_saved() {
    let (mut checkout, _) = rendered_checkout();
    let mut moved = task("APP-abcd", "abcd", "First");
    moved.fields.insert("title".parse().unwrap(), text("Moved"));
    checkout.restart();

    checkout.renderer.before_write().unwrap();
    checkout
        .renderer
        .after_write(&board(vec![moved], vec![]))
        .unwrap();

    assert!(checkout.page(PAGE).contains("title: Moved"));
}

#[test]
fn a_file_written_by_an_interrupted_render_is_not_a_hand_edit() {
    let (mut checkout, page) = rendered_checkout();
    let mut moved = task("APP-abcd", "abcd", "First");
    moved.fields.insert("title".parse().unwrap(), text("Moved"));
    let view = board(vec![moved], vec![]);
    let before = checkout.record().unwrap();
    checkout.render(&view);
    let written = Hash::of(fs::read(&page).unwrap().as_slice());
    checkout
        .record_file()
        .save(&Record {
            intent: Some(Intent {
                tips: before.tips.clone(),
                files: [(PAGE.to_owned(), written)].into(),
            }),
            ..before
        })
        .unwrap();
    checkout.restart();

    checkout.renderer.before_write().unwrap();
    checkout.renderer.after_write(&view).unwrap();

    let record = checkout.record().unwrap();
    assert_eq!(record.intent, None);
    assert_eq!(record.files[PAGE].hash, written);
}

#[test]
fn an_edit_of_a_file_that_only_an_interrupted_render_created_stops_a_command() {
    let (mut checkout, _) = rendered_checkout();
    let before = checkout.record().unwrap();
    let new_page = "APP/APP-bcde.md";
    checkout.render(&board(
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
        .record_file()
        .save(&Record {
            intent: Some(Intent {
                tips: before.tips.clone(),
                files: [(new_page.to_owned(), written)].into(),
            }),
            ..before
        })
        .unwrap();
    let edited = checkout.tasks_dir().join(new_page);
    fs::write(&edited, "hand edit\n").unwrap();
    checkout.restart();

    let error = checkout.renderer.before_write().unwrap_err();

    assert!(
        error.to_string().contains(edited.to_str().unwrap()),
        "{error}"
    );
}

const OTHER_PAGE: &str = "APP/APP-bcde.md";

fn two_tasks(first_title: &str) -> trail_board::BoardView {
    let mut first = task("APP-abcd", "abcd", "First");
    first
        .fields
        .insert("title".parse().unwrap(), text(first_title));
    board(vec![first, task("APP-bcde", "bcde", "Second")], vec![])
}

fn checkout_with_two_pages() -> Checkout {
    let mut checkout = Checkout::plain_git();
    checkout.render(&two_tasks("First"));
    checkout
}

#[test]
fn a_page_edited_during_a_write_is_not_replaced_when_another_page_changes() {
    let mut checkout = checkout_with_two_pages();
    checkout.renderer.before_write().unwrap();
    let other = checkout.tasks_dir().join(OTHER_PAGE);
    let edited = format!("{}hand edit\n", fs::read_to_string(&other).unwrap());
    fs::write(&other, &edited).unwrap();
    let recorded = checkout.record().unwrap();

    let error = checkout
        .renderer
        .after_write(&two_tasks("Moved"))
        .unwrap_err();

    assert!(
        error.to_string().contains(other.to_str().unwrap()),
        "{error}"
    );
    assert_eq!(fs::read_to_string(&other).unwrap(), edited);
    assert!(checkout.page(PAGE).contains("title: First"));
    assert_eq!(checkout.record().unwrap(), recorded);
}

#[test]
fn a_page_edited_during_a_write_is_not_removed() {
    let mut checkout = checkout_with_two_pages();
    checkout.renderer.before_write().unwrap();
    let other = checkout.tasks_dir().join(OTHER_PAGE);
    fs::write(&other, "hand edit\n").unwrap();

    let error = checkout
        .renderer
        .after_write(&board(vec![task("APP-abcd", "abcd", "First")], vec![]))
        .unwrap_err();

    assert!(
        error.to_string().contains(other.to_str().unwrap()),
        "{error}"
    );
    assert_eq!(fs::read_to_string(&other).unwrap(), "hand edit\n");
}

#[test]
fn the_next_command_stops_on_a_page_edited_during_a_write() {
    let mut checkout = checkout_with_two_pages();
    checkout.renderer.before_write().unwrap();
    let other = checkout.tasks_dir().join(OTHER_PAGE);
    fs::write(&other, "hand edit\n").unwrap();
    checkout
        .renderer
        .after_write(&two_tasks("Moved"))
        .unwrap_err();
    checkout.restart();

    let error = checkout.renderer.before_write().unwrap_err();

    assert!(
        error.to_string().contains(other.to_str().unwrap()),
        "{error}"
    );
}
