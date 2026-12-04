use std::fs;
use std::path::{Path, PathBuf};

use trail_commands::{Label, TaskFiles};
use trail_testkit::Fixture;

use crate::{Checkout, id, project, store_view, task};

#[test]
fn a_task_file_is_written_under_its_project_key_and_display_key() {
    let mut checkout = Checkout::plain_git();

    checkout.write(&store_view(vec![task("APP-abcd", "abcd", "First")], vec![]));

    assert_eq!(
        checkout.read_file("APP/APP-abcd.md"),
        "---
title: First
project: APP
kind: TASK
status: NOT STARTED
created_at: 2026-11-27T00:00:00.000Z
updated_at: 2026-11-28T12:00:00.000Z
---
"
    );
}

#[test]
fn a_project_file_is_written_as_project_md_in_its_directory() {
    let mut checkout = Checkout::plain_git();

    checkout.write(&store_view(vec![], vec![project("APP", "p")]));

    assert_eq!(
        checkout.read_file("APP/PROJECT.md"),
        "---
key: APP
name: Application
created_at: 2026-11-27T00:00:00.000Z
updated_at: 2026-11-28T12:00:00.000Z
---
"
    );
}

#[test]
fn project_files_with_the_same_key_use_their_shortest_unique_id_prefixes() {
    let mut checkout = Checkout::plain_git();
    let view = store_view(
        vec![],
        vec![
            project("APP", "pqrs1"),
            project("APP", "pqrs2"),
            project("APP", "q"),
        ],
    );

    checkout.write(&view);

    assert!(checkout.exists("APP/PROJECT-pqrs1.md"));
    assert!(checkout.exists("APP/PROJECT-pqrs2.md"));
    assert!(checkout.exists("APP/PROJECT-q000.md"));
    assert!(!checkout.exists("APP/PROJECT.md"));
}

#[test]
fn a_task_without_its_project_has_its_file_written_under_the_ids() {
    let mut checkout = Checkout::plain_git();
    let mut orphan = task("unused", "abcd", "Orphan");
    orphan.project = Some(Label {
        id: id("mmmm"),
        name: None,
    });
    orphan.key = orphan.id.to_string();

    checkout.write(&store_view(vec![orphan.clone()], vec![]));

    let path = format!("{}/{}.md", id("mmmm"), orphan.id);
    assert!(
        checkout
            .read_file(&path)
            .contains(&format!("project: {}\n", id("mmmm")))
    );
}

#[test]
fn entities_that_hold_newer_data_or_lack_placement_times_or_key_get_no_file() {
    let mut checkout = Checkout::plain_git();
    let mut newer = task("APP-bcde", "bcde", "Newer");
    newer.holds_newer_data = true;
    let mut unplaced = task("APP-cdef", "cdef", "Unplaced");
    unplaced.project = None;
    let mut untimed = task("APP-defg", "defg", "Untimed");
    untimed.created_at = None;
    let mut newer_project = project("NEW", "n");
    newer_project.holds_newer_data = true;
    let mut keyless = project("KEY", "k");
    keyless.key = None;
    let mut untimed_project = project("TIM", "t");
    untimed_project.updated_at = None;

    checkout.write(&store_view(
        vec![newer, unplaced, untimed],
        vec![newer_project, keyless, untimed_project],
    ));

    let written: Vec<_> = fs::read_dir(checkout.tasks_dir())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(written, [".gitignore"]);
}

#[test]
fn a_bare_repository_writes_no_task_files() {
    let fixture = Fixture::new();
    let root = fixture.bare_repo("bare.git");
    let before = listing(&root);
    let mut checkout = Checkout::of(fixture, root.clone());

    checkout.task_files.check_unchanged(None).unwrap();
    checkout
        .task_files
        .write(
            &store_view(vec![task("APP-abcd", "abcd", "First")], vec![]),
            Vec::new(),
        )
        .unwrap();

    assert_eq!(listing(&root), before);
}

fn listing(directory: &Path) -> Vec<PathBuf> {
    let mut paths = vec![];
    let mut pending = vec![directory.to_owned()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path.clone());
            }
            paths.push(path);
        }
    }
    paths.sort();
    paths
}
