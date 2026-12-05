use std::{fs, path::PathBuf};

use serde_json::json;

use crate::Trail;

const SOURCE_PATH: &str = ".trail/tasks";
const LEGACY_TASK: &str = "\
---
title: Verify the release
status: IN PROGRESS
kind: TASK
priority: HIGH
assignee: Alex Owner
reporter: Terry Reporter
created_at: 2026-12-05T02:44:08.274Z
updated_at: 2026-12-05T02:44:08.511Z
---

# Verify the release

Confirm the shipped files.
";

fn source(trail: &Trail) -> (PathBuf, String) {
    let repo = trail.fixture.git_repo("legacy-source");
    let project = repo.join(SOURCE_PATH).join("APP");
    fs::create_dir_all(&project).unwrap();
    // The legacy writer uses a task file and directory even without PROJECT.md.
    fs::write(project.join("APP-1.md"), LEGACY_TASK).unwrap();
    trail.fixture.git(&repo, &["add", "--", SOURCE_PATH]);
    trail.fixture.git(&repo, &["commit", "-m", "Snapshot"]);
    let commit = trail.fixture.git(&repo, &["rev-parse", "HEAD"]);
    (
        repo,
        String::from_utf8(commit.stdout).unwrap().trim().to_owned(),
    )
}

#[test]
fn import_refuses_an_uninitialized_destination_in_both_modes_without_writing() {
    let trail = Trail::default();
    let refs = trail.git(&["for-each-ref"]);
    let objects = trail.git(&["count-objects", "-v"]);

    for args in [vec!["import-legacy", "--dry-run"], vec!["import-legacy"]] {
        let result = trail.run(&args);
        assert_eq!(result.code, 1, "{}", result.stderr);
        assert_eq!(
            result.stderr,
            "Error: Trail isn't set up in this repository\nHint: Run `trail init` to set it up.\n"
        );
        assert!(result.stdout.is_empty());
    }

    assert_eq!(trail.git(&["for-each-ref"]), refs);
    assert_eq!(trail.git(&["count-objects", "-v"]), objects);
    assert!(!trail.dir.join(".trail").exists());
    assert!(!trail.dir.join(".git/trail").exists());
}

#[test]
fn preview_validates_the_committed_state_without_writing_to_either_repository() {
    let trail = Trail::initialized();
    let (repo, commit) = source(&trail);
    let path = repo.join(SOURCE_PATH).join("APP/APP-1.md");
    fs::write(&path, b"Uncommitted text, not a valid task").unwrap();
    let refs = trail.git(&["for-each-ref"]);
    let objects = trail.git(&["count-objects", "-v"]);
    let config = fs::read(trail.dir.join(".git/config")).unwrap();
    let writer_state = trail.dir.join(".git/trail");
    fs::remove_dir_all(&writer_state).unwrap();

    let report = trail.json(&[
        "import-legacy",
        "--source",
        repo.to_str().unwrap(),
        "--commit",
        &commit,
        "--path",
        SOURCE_PATH,
        "--dry-run",
    ]);

    assert_eq!(
        report["source"],
        json!({"commit": commit, "path": SOURCE_PATH})
    );
    assert_eq!(
        report["counts"],
        json!({
            "projects": 1, "tasks": 1, "identities": 2, "parent_links": 0,
            "relations": {"blocked_by": 0, "depends_on": 0, "related": 0},
        })
    );
    assert_eq!(report["dry_run"], true);
    assert_eq!(trail.git(&["for-each-ref"]), refs);
    assert_eq!(trail.git(&["count-objects", "-v"]), objects);
    assert_eq!(fs::read(trail.dir.join(".git/config")).unwrap(), config);
    assert_eq!(
        fs::read(path).unwrap(),
        b"Uncommitted text, not a valid task"
    );
    assert!(!writer_state.exists());
    assert!(!trail.dir.join(SOURCE_PATH).exists());
}

#[test]
fn publish_appends_one_commit_and_preserves_current_task_data() {
    let trail = Trail::initialized();
    let (repo, commit) = source(&trail);
    let previous = trail.git(&["rev-parse", "refs/trail/data"]);
    let heads = trail.git(&["for-each-ref", "refs/heads"]);

    let report = trail.json(&[
        "import-legacy",
        "--source",
        repo.to_str().unwrap(),
        "--commit",
        &commit,
        "--path",
        SOURCE_PATH,
    ]);

    assert_eq!(report["dry_run"], false);
    assert_eq!(
        trail.git(&["show", "-s", "--format=%P", "refs/trail/data"]),
        previous
    );
    assert_eq!(trail.git(&["for-each-ref", "refs/heads"]), heads);
    let task = trail.json(&["task", "show", "APP-1"]);
    assert_eq!(task["title"], "Verify the release");
    assert_eq!(task["status"], "IN PROGRESS");
    assert_eq!(task["priority"], "HIGH");
    assert_eq!(task["body"], "Confirm the shipped files.\n");
    assert_eq!(task["assignee"]["name"], "Alex Owner");
    assert_eq!(task["reporter"]["name"], "Terry Reporter");
    assert_ne!(task["assignee"]["id"], task["reporter"]["id"]);
    assert_eq!(task["created_at"], "2026-12-05T02:44:08.274Z");
    assert_eq!(task["updated_at"], task["created_at"]);
    let history = trail.json(&["task", "history", "APP-1"]);
    assert_eq!(history[0]["source"], "import");
    assert_eq!(
        history[0]["provenance"],
        json!({"commit": commit, "path": ".trail/tasks/APP/APP-1.md"})
    );
    let file = trail
        .dir
        .join(SOURCE_PATH)
        .join("APP")
        .join(format!("{}.md", task["key"].as_str().unwrap()));
    assert!(
        fs::read_to_string(file)
            .unwrap()
            .contains("Confirm the shipped files.")
    );
}
