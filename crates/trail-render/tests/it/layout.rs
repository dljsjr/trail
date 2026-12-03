use std::fs;
use std::path::{Path, PathBuf};

use trail_commands::{BoardRenderer, Label};
use trail_testkit::Fixture;

use crate::{Checkout, id, project, store_view, task};

#[test]
fn a_task_renders_under_its_project_key_and_display_key() {
    let mut checkout = Checkout::plain_git();

    checkout.render(&store_view(vec![task("APP-abcd", "abcd", "First")], vec![]));

    assert_eq!(
        checkout.page("APP/APP-abcd.md"),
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
fn a_project_renders_as_project_md_in_its_directory() {
    let mut checkout = Checkout::plain_git();

    checkout.render(&store_view(vec![], vec![project("APP", "p")]));

    assert_eq!(
        checkout.page("APP/PROJECT.md"),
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
fn projects_that_share_a_key_render_under_their_shortest_unique_id_prefixes() {
    let mut checkout = Checkout::plain_git();
    let view = store_view(
        vec![],
        vec![
            project("APP", "pqrs1"),
            project("APP", "pqrs2"),
            project("APP", "q"),
        ],
    );

    checkout.render(&view);

    assert!(checkout.exists("APP/PROJECT-pqrs1.md"));
    assert!(checkout.exists("APP/PROJECT-pqrs2.md"));
    assert!(checkout.exists("APP/PROJECT-q000.md"));
    assert!(!checkout.exists("APP/PROJECT.md"));
}

#[test]
fn a_task_whose_project_is_not_in_the_clone_renders_under_the_ids() {
    let mut checkout = Checkout::plain_git();
    let mut orphan = task("unused", "abcd", "Orphan");
    orphan.project = Some(Label {
        id: id("mmmm"),
        name: None,
    });
    orphan.key = orphan.id.to_string();

    checkout.render(&store_view(vec![orphan.clone()], vec![]));

    let path = format!("{}/{}.md", id("mmmm"), orphan.id);
    assert!(
        checkout
            .page(&path)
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

    checkout.render(&store_view(
        vec![newer, unplaced, untimed],
        vec![newer_project, keyless, untimed_project],
    ));

    let rendered: Vec<_> = fs::read_dir(checkout.tasks_dir())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(rendered, [".gitignore"]);
}

#[test]
fn a_bare_repository_renders_nothing() {
    let fixture = Fixture::new();
    let root = fixture.bare_repo("bare.git");
    let before = listing(&root);
    let mut checkout = Checkout::of(fixture, root.clone());

    checkout.renderer.before_read(None).unwrap();
    checkout
        .renderer
        .after_write(&store_view(vec![task("APP-abcd", "abcd", "First")], vec![]))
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
