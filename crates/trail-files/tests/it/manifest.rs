use std::fs;
use std::time::{Duration, SystemTime};

use trail_file_manifest::{Hash, TaskPath};
use trail_layout::Tips;

use crate::{Checkout, depends_on, id, modified, project, set_modified, store_view, task, text};

#[test]
fn the_manifest_holds_the_tips_and_each_written_file() {
    let mut checkout = Checkout::plain_git();
    let mut view = store_view(
        vec![task("APP-abcd", "abcd", "First")],
        vec![project("APP", "p")],
    );
    view.tips.identities = Some([0x22; 20].into());
    view.tips.projects = Some([0x33; 20].into());

    checkout.write(&view);

    let record = checkout.manifest().unwrap();
    assert_eq!(
        record.tips,
        Tips {
            identities: Some([0x22; 20].into()),
            tasks: Some([0x11; 20].into()),
            projects: Some([0x33; 20].into()),
        }
    );
    assert!(record.intended.is_empty());
    let files: Vec<_> = record.files.keys().map(TaskPath::as_str).collect();
    assert_eq!(files, ["APP/APP-abcd.md", "APP/PROJECT.md"]);
    let task_file = &record.files["APP/APP-abcd.md"];
    assert_eq!(task_file.entity, id("abcd"));
    assert_eq!(
        task_file.hash,
        Hash::of(checkout.read_file("APP/APP-abcd.md").as_bytes())
    );
}

#[test]
fn a_write_replaces_only_the_files_that_changed() {
    let mut checkout = Checkout::plain_git();
    let mut changed = task("APP-abcd", "abcd", "First");
    let untouched = task("APP-bcde", "bcde", "Second");
    checkout.write(&store_view(
        vec![changed.clone(), untouched.clone()],
        vec![],
    ));
    let long_ago = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    set_modified(&checkout.tasks_dir().join("APP/APP-bcde.md"), long_ago);

    changed
        .fields
        .insert("title".parse().unwrap(), text("Renamed"));
    checkout.write(&store_view(vec![changed, untouched], vec![]));

    assert!(
        checkout
            .read_file("APP/APP-abcd.md")
            .contains("title: Renamed")
    );
    assert_eq!(
        modified(&checkout.tasks_dir().join("APP/APP-bcde.md")),
        long_ago
    );
}

#[test]
fn a_changed_display_key_writes_the_new_file_and_removes_the_old_file() {
    let mut checkout = Checkout::plain_git();
    checkout.write(&store_view(vec![task("APP-abcd", "abcd", "First")], vec![]));

    checkout.write(&store_view(
        vec![task("APP-abcde", "abcd", "First")],
        vec![],
    ));

    assert!(checkout.exists("APP/APP-abcde.md"));
    assert!(!checkout.exists("APP/APP-abcd.md"));
    let record = checkout.manifest().unwrap();
    assert_eq!(
        record
            .files
            .keys()
            .map(TaskPath::as_str)
            .collect::<Vec<_>>(),
        ["APP/APP-abcde.md"]
    );
}

#[test]
fn a_task_file_that_cites_a_renamed_task_is_written_again() {
    let mut checkout = Checkout::plain_git();
    let mut citing = task("APP-bcde", "bcde", "Citing");
    let mut peer = task("APP-abcd", "abcd", "Peer");
    depends_on(&mut citing, &peer);
    checkout.write(&store_view(vec![citing.clone(), peer.clone()], vec![]));

    peer.key = "APP-abcde".to_owned();
    citing.relations.clear();
    depends_on(&mut citing, &peer);
    checkout.write(&store_view(vec![citing, peer], vec![]));

    assert!(
        checkout
            .read_file("APP/APP-bcde.md")
            .contains("- APP-abcde")
    );
}

#[test]
fn bytes_that_no_manifest_explains_are_saved_aside_before_a_write() {
    let mut checkout = Checkout::plain_git();
    let view = store_view(vec![task("APP-abcd", "abcd", "First")], vec![]);
    checkout.write(&view);
    fs::remove_file(checkout.manifest_file().path()).unwrap();
    let path = checkout.tasks_dir().join("APP/APP-abcd.md");
    fs::write(&path, "left behind").unwrap();
    checkout.restart();

    let aside = checkout.write(&view);

    assert_eq!(fs::read_to_string(&aside[0].saved).unwrap(), "left behind");
    assert!(
        checkout
            .read_file("APP/APP-abcd.md")
            .contains("title: First")
    );
}

#[test]
fn a_deleted_file_is_written_again() {
    let mut checkout = Checkout::plain_git();
    let view = store_view(vec![task("APP-abcd", "abcd", "First")], vec![]);
    checkout.write(&view);
    fs::remove_file(checkout.tasks_dir().join("APP/APP-abcd.md")).unwrap();

    checkout.write(&view);

    assert!(checkout.exists("APP/APP-abcd.md"));
}

#[test]
fn a_tip_that_moved_without_changing_a_file_is_recorded() {
    let mut checkout = Checkout::plain_git();
    let mut view = store_view(vec![task("APP-abcd", "abcd", "First")], vec![]);
    checkout.write(&view);

    view.tips.identities = Some([0x44; 20].into());
    checkout.write(&view);

    assert_eq!(
        checkout.manifest().unwrap().tips.identities,
        Some([0x44; 20].into())
    );
}
