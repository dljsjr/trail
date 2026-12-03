use std::fs;
use std::time::{Duration, SystemTime};

use trail_render_record::{Hash, Tips};

use crate::{Checkout, depends_on, id, modified, project, set_modified, store_view, task, text};

#[test]
fn rendering_records_the_tips_and_each_written_file() {
    let mut checkout = Checkout::plain_git();
    let mut view = store_view(
        vec![task("APP-abcd", "abcd", "First")],
        vec![project("APP", "p")],
    );
    view.tips.identities = Some("2".repeat(40));
    view.tips.projects = Some("3".repeat(40));

    checkout.render(&view);

    let record = checkout.record().unwrap();
    assert_eq!(
        record.tips,
        Tips {
            identities: Some("2".repeat(40)),
            tasks: Some("1".repeat(40)),
            projects: Some("3".repeat(40)),
        }
    );
    assert_eq!(record.intent, None);
    let files: Vec<_> = record.files.keys().collect();
    assert_eq!(files, ["APP/APP-abcd.md", "APP/PROJECT.md"]);
    let task_file = &record.files["APP/APP-abcd.md"];
    assert_eq!(task_file.entity, id("abcd"));
    assert_eq!(
        task_file.hash,
        Hash::of(checkout.page("APP/APP-abcd.md").as_bytes())
    );
}

#[test]
fn a_render_rewrites_only_the_files_that_changed() {
    let mut checkout = Checkout::plain_git();
    let mut changed = task("APP-abcd", "abcd", "First");
    let untouched = task("APP-bcde", "bcde", "Second");
    checkout.render(&store_view(
        vec![changed.clone(), untouched.clone()],
        vec![],
    ));
    let long_ago = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    set_modified(&checkout.tasks_dir().join("APP/APP-bcde.md"), long_ago);

    changed
        .fields
        .insert("title".parse().unwrap(), text("Renamed"));
    checkout.render(&store_view(vec![changed, untouched], vec![]));

    assert!(checkout.page("APP/APP-abcd.md").contains("title: Renamed"));
    assert_eq!(
        modified(&checkout.tasks_dir().join("APP/APP-bcde.md")),
        long_ago
    );
}

#[test]
fn a_changed_display_key_renders_under_the_new_name_and_removes_the_old_file() {
    let mut checkout = Checkout::plain_git();
    checkout.render(&store_view(vec![task("APP-abcd", "abcd", "First")], vec![]));

    checkout.render(&store_view(
        vec![task("APP-abcde", "abcd", "First")],
        vec![],
    ));

    assert!(checkout.exists("APP/APP-abcde.md"));
    assert!(!checkout.exists("APP/APP-abcd.md"));
    let record = checkout.record().unwrap();
    assert_eq!(
        record.files.keys().collect::<Vec<_>>(),
        ["APP/APP-abcde.md"]
    );
}

#[test]
fn a_task_that_cites_a_renamed_task_is_rendered_again() {
    let mut checkout = Checkout::plain_git();
    let mut citing = task("APP-bcde", "bcde", "Citing");
    let mut peer = task("APP-abcd", "abcd", "Peer");
    depends_on(&mut citing, &peer);
    checkout.render(&store_view(vec![citing.clone(), peer.clone()], vec![]));

    peer.key = "APP-abcde".to_owned();
    citing.relations.clear();
    depends_on(&mut citing, &peer);
    checkout.render(&store_view(vec![citing, peer], vec![]));

    assert!(checkout.page("APP/APP-bcde.md").contains("- APP-abcde"));
}

#[test]
fn a_missing_record_never_overwrites_bytes_it_cannot_explain() {
    let mut checkout = Checkout::plain_git();
    let view = store_view(vec![task("APP-abcd", "abcd", "First")], vec![]);
    checkout.render(&view);
    fs::remove_file(checkout.record_file().path()).unwrap();
    let page = checkout.tasks_dir().join("APP/APP-abcd.md");
    fs::write(&page, "left behind").unwrap();
    checkout.restart();

    checkout.render(&view);

    assert_eq!(checkout.page("APP/APP-abcd.md"), "left behind");
    assert!(
        checkout.record().unwrap().pinned["APP/APP-abcd.md"]
            .base
            .is_none()
    );
}

#[test]
fn a_deleted_file_is_rendered_again() {
    let mut checkout = Checkout::plain_git();
    let view = store_view(vec![task("APP-abcd", "abcd", "First")], vec![]);
    checkout.render(&view);
    fs::remove_file(checkout.tasks_dir().join("APP/APP-abcd.md")).unwrap();

    checkout.render(&view);

    assert!(checkout.exists("APP/APP-abcd.md"));
}

#[test]
fn a_tip_that_moved_without_changing_a_page_is_recorded() {
    let mut checkout = Checkout::plain_git();
    let mut view = store_view(vec![task("APP-abcd", "abcd", "First")], vec![]);
    checkout.render(&view);

    view.tips.identities = Some("4".repeat(40));
    checkout.render(&view);

    assert_eq!(
        checkout.record().unwrap().tips.identities,
        Some("4".repeat(40))
    );
}
