use std::{
    fs,
    path::{Path, PathBuf},
};

use serde_json::{Value, json};
use trail_op::EntityType;
use trail_store::Store;

use crate::{Run, Trail};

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
    let commit = commit_source(trail, &repo);
    (repo, commit)
}

fn commit_source(trail: &Trail, repo: &Path) -> String {
    trail.fixture.git(repo, &["add", "--", SOURCE_PATH]);
    trail.fixture.git(repo, &["commit", "-m", "Snapshot"]);
    let commit = trail.fixture.git(repo, &["rev-parse", "HEAD"]);
    String::from_utf8(commit.stdout).unwrap().trim().to_owned()
}

#[test]
fn show_and_edit_accept_an_imported_task_alias() {
    let trail = Trail::initialized();
    let (repo, commit) = source(&trail);
    trail.ok(&import_args(&repo, &commit));
    let task = trail.json(&["task", "show", "APP-1"]);
    let id = task["id"].as_str().unwrap();
    let base = trail.ok(&["md", "show", id]);
    assert_eq!(trail.ok(&["md", "show", "APP-1"]), base);

    let run = Run::of(crate::md::editor(
        &trail,
        "APP-1",
        r#"printf 'Revised in Trail.\n' >> "$1""#,
    ));

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.is_empty());
    assert!(
        trail
            .ok(&["md", "show", id])
            .ends_with("Revised in Trail.\n")
    );
}

#[test]
fn re_saving_the_same_imported_body_stores_a_resolved_legacy_mention() {
    let trail = Trail::initialized();
    let (repo, _) = source(&trail);
    let path = repo.join(SOURCE_PATH).join("APP/APP-1.md");
    fs::write(
        &path,
        LEGACY_TASK.replace("Confirm the shipped files.", "See APP-1."),
    )
    .unwrap();
    let commit = commit_source(&trail, &repo);
    trail.ok(&import_args(&repo, &commit));
    let before = trail.json(&["task", "show", "APP-1"]);
    let raw = before["body"].as_str().unwrap();
    assert!(raw.ends_with("See APP-1.\n"), "{raw}");

    trail.ok(&["task", "update", "APP-1", "--desc", raw]);

    let id = before["id"].as_str().unwrap();
    let store = Store::open(trail.backend()).unwrap();
    let log = store
        .snapshot()
        .unwrap()
        .log(EntityType::Task, id.parse().unwrap())
        .unwrap()
        .unwrap();
    let latest = log.records().iter().last().unwrap();
    let written: Value = serde_json::from_slice(latest.as_bytes()).unwrap();
    assert_eq!(written["op"], "set_body");
    assert_eq!(
        written["payload"]["body"],
        raw.replace("APP-1", &format!("<trail:task:{id}>"))
    );
}

fn with_fields(task: &str, fields: &str) -> String {
    task.replacen("\n---\n", &format!("\n{fields}\n---\n"), 1)
}

fn add_move(repo: &Path, from: &str, to: &str) {
    let (project, _) = from.split_once('-').unwrap();
    let directory = repo.join(SOURCE_PATH).join(project);
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join(format!("{from}.moved")), format!("{to}\n")).unwrap();
}

fn import_args<'a>(repo: &'a Path, commit: &'a str) -> [&'a str; 7] {
    [
        "import-legacy",
        "--source",
        repo.to_str().unwrap(),
        "--commit",
        commit,
        "--path",
        SOURCE_PATH,
    ]
}

#[test]
fn import_refuses_an_uninitialized_destination_in_both_modes_without_writing() {
    let trail = Trail::default();
    let (repo, commit) = source(&trail);
    let refs = trail.git(&["for-each-ref"]);
    let objects = trail.git(&["count-objects", "-v"]);
    let args = import_args(&repo, &commit);
    let preview_args: Vec<_> = args.into_iter().chain(["--dry-run"]).collect();

    for args in [&preview_args[..], &args[..]] {
        let result = trail.run(args);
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
            "archived_tasks": 0, "moved_keys": 0,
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
fn destination_git_overrides_do_not_replace_the_named_source() {
    let trail = Trail::initialized();
    let (repo, commit) = source(&trail);
    let lookup = trail
        .fixture
        .command("git", &trail.dir)
        .args(["cat-file", "-e", &commit])
        .output()
        .unwrap();
    assert!(
        !lookup.status.success(),
        "the source commit must not exist in the destination"
    );
    let mut command = trail
        .fixture
        .command(env!("CARGO_BIN_EXE_trail"), trail.fixture.root());
    command
        .env("GIT_DIR", trail.dir.join(".git"))
        .env("GIT_WORK_TREE", &trail.dir)
        .args(["-C", trail.dir.to_str().unwrap(), "-f", "json"])
        .args(import_args(&repo, &commit))
        .arg("--dry-run");

    let result = Run::of(command);

    assert_eq!(result.code, 0, "{}", result.stderr);
    let report: Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(
        report["source"],
        json!({"commit": commit, "path": SOURCE_PATH})
    );
}

#[test]
fn all_three_source_flags_are_required() {
    let trail = Trail::initialized();
    let (repo, commit) = source(&trail);
    let options = [
        ("--source", repo.to_str().unwrap()),
        ("--commit", commit.as_str()),
        ("--path", SOURCE_PATH),
    ];
    for (missing, _) in options {
        let args: Vec<_> = ["import-legacy", "--dry-run"]
            .into_iter()
            .chain(
                options
                    .iter()
                    .filter(|(flag, _)| *flag != missing)
                    .flat_map(|&(flag, value)| [flag, value]),
            )
            .collect();
        let result = trail.run(&args);
        assert_eq!(result.code, 2, "{}", result.stderr);
        assert!(result.stderr.contains(missing), "{}", result.stderr);
        assert!(result.stdout.is_empty());
    }
}

#[test]
fn an_occupied_old_task_directory_does_not_affect_legacy_import() {
    let trail = Trail::initialized();
    let (repo, commit) = source(&trail);
    let old_file = trail.dir.join(SOURCE_PATH).join("APP/APP-1.md");
    fs::create_dir_all(old_file.parent().unwrap()).unwrap();
    fs::write(&old_file, b"Old uncommitted bytes").unwrap();
    let before = trail.git(&["rev-parse", "refs/trail/data"]);
    let publish = import_args(&repo, &commit);
    let preview: Vec<_> = publish.into_iter().chain(["--dry-run"]).collect();

    assert_eq!(trail.json(&preview)["dry_run"], true);
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);
    assert_eq!(fs::read(&old_file).unwrap(), b"Old uncommitted bytes");
    assert_eq!(trail.json(&publish)["dry_run"], false);
    assert_eq!(
        trail.json(&["task", "show", "APP-1"])["title"],
        "Verify the release"
    );
    assert_eq!(fs::read(old_file).unwrap(), b"Old uncommitted bytes");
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
    let store = Store::open(trail.backend()).unwrap();
    let snapshot = store.snapshot().unwrap();
    for (field, alias) in [("assignee", "Alex Owner"), ("reporter", "Terry Reporter")] {
        let id = task[field]["id"].as_str().unwrap().parse().unwrap();
        let log = snapshot.log(EntityType::Identity, id).unwrap().unwrap();
        let create: Value = serde_json::from_slice(log.records().first().as_bytes()).unwrap();
        assert_eq!(create["payload"]["fields"]["aliases"], json!([alias]));
    }
    assert_eq!(task["created_at"], "2026-12-05T02:44:08.274Z");
    assert_eq!(task["updated_at"], task["created_at"]);
    let history = trail.json(&["task", "history", "APP-1"]);
    assert_eq!(history[0]["source"], "import");
    assert_eq!(
        history[0]["provenance"],
        json!({"commit": commit, "path": ".trail/tasks/APP/APP-1.md"})
    );
    assert!(!trail.dir.join(SOURCE_PATH).exists());
}

#[test]
fn failure_to_save_the_local_identity_does_not_hide_a_published_import() {
    let trail = Trail::initialized();
    let (repo, commit) = source(&trail);
    let previous = trail.git(&["rev-parse", "refs/trail/data"]);
    let lock = trail.dir.join(".git/config.lock");
    fs::write(&lock, b"another Git writer").unwrap();

    let result = trail.run(&import_args(&repo, &commit));

    assert_eq!(result.code, 1, "{}", result.stderr);
    assert!(
        result.stderr.starts_with(
            "Error: Saved your change, but couldn't save the Git setting `trail.identity`\n"
        ),
        "{}",
        result.stderr
    );
    assert_eq!(
        trail.git(&["show", "-s", "--format=%P", "refs/trail/data"]),
        previous
    );
    assert_eq!(
        trail.json(&["task", "show", "APP-1"])["title"],
        "Verify the release"
    );
    assert_eq!(fs::read(lock).unwrap(), b"another Git writer");
}

#[test]
fn preview_and_publish_resolve_parents_and_forward_peer_links() {
    let trail = Trail::initialized();
    let (repo, _) = source(&trail);
    let app = repo.join(SOURCE_PATH).join("APP");
    let subtask_dir = app.join("APP-1");
    fs::create_dir(&subtask_dir).unwrap();
    fs::write(
        app.join("APP-1.md"),
        with_fields(LEGACY_TASK, "depends_on: [APP-2]"),
    )
    .unwrap();
    let child = LEGACY_TASK
        .replace("Verify the release", "Write the checklist")
        .replace("kind: TASK", "kind: SUBTASK")
        .replace("status: IN PROGRESS", "status: NOT STARTED")
        .replace("assignee: Alex Owner", "assignee: UNASSIGNED");
    fs::write(
        subtask_dir.join("APP-2.md"),
        with_fields(&child, "blocked_by: [APP-1]\nrelated: [APP-1]"),
    )
    .unwrap();
    let commit = commit_source(&trail, &repo);
    let args = import_args(&repo, &commit);
    let preview_args: Vec<_> = args.into_iter().chain(["--dry-run"]).collect();

    let preview = trail.json(&preview_args);
    let text = trail.ok(&preview_args);
    assert!(
        text.contains("Parent links: 1. Relations: 1 `blocked_by`, 1 `depends_on`, 1 `related`.")
    );
    let root = trail.dir.join(".git/trail/cache/root");
    assert!(!root.exists(), "preview did not publish a cache");
    let publish = trail.json(&args);
    let warmed = fs::read(&root).unwrap();

    assert_eq!(preview["counts"], publish["counts"]);
    assert_eq!(preview["counts"]["parent_links"], 1);
    assert_eq!(
        preview["counts"]["relations"],
        json!({"blocked_by": 1, "depends_on": 1, "related": 1})
    );
    let parent = trail.json(&["task", "show", "APP-1"]);
    assert_eq!(
        fs::read(&root).unwrap(),
        warmed,
        "first read did not need to refresh"
    );
    let child = trail.json(&["task", "show", "APP-2"]);
    assert_eq!(child["parent"], parent["key"]);
    assert_eq!(child["blocked_by"], json!([parent["key"]]));
    assert_eq!(child["related"], json!([parent["key"]]));
    assert_eq!(parent["depends_on"], json!([child["key"]]));
    assert_eq!(child["assignee"]["name"], "UNASSIGNED");
    assert_eq!(child["reporter"]["id"], parent["reporter"]["id"]);
    let history = trail.json(&["task", "history", "APP-2"]);
    assert_eq!(history[0]["op"], "create");
    assert_eq!(history[1]["op"], "add_relation");
    assert_eq!(history[1]["source"], "command");
    assert_eq!(history[1]["time"], history[0]["time"]);
}

#[test]
fn both_modes_refuse_a_missing_relation_target_without_partial_changes() {
    let trail = Trail::initialized();
    let (repo, _) = source(&trail);
    let path = repo.join(SOURCE_PATH).join("APP/APP-1.md");
    fs::write(path, with_fields(LEGACY_TASK, "related: [APP-99]")).unwrap();
    let commit = commit_source(&trail, &repo);
    let args = import_args(&repo, &commit);
    let preview_args: Vec<_> = args.into_iter().chain(["--dry-run"]).collect();
    let before = trail.git(&["rev-parse", "refs/trail/data"]);
    let objects = trail.git(&["count-objects", "-v"]);
    let config = fs::read(trail.dir.join(".git/config")).unwrap();

    let preview = trail.run(&preview_args);
    let publish = trail.run(&args);

    assert_eq!(publish.code, 1);
    assert_eq!(preview.code, 1);
    assert_eq!(preview.stderr, publish.stderr);
    assert_eq!(
        publish.stderr,
        "Error: Legacy task `APP-1` names missing task `APP-99` in `related`\n"
    );
    assert!(preview.stdout.is_empty() && publish.stdout.is_empty());
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);
    assert_eq!(trail.git(&["count-objects", "-v"]), objects);
    assert_eq!(fs::read(trail.dir.join(".git/config")).unwrap(), config);
    assert!(!trail.dir.join(SOURCE_PATH).exists());
}

#[test]
fn both_modes_refuse_a_repeat_without_changing_the_store_config_or_worktree() {
    let trail = Trail::initialized();
    let (repo, commit) = source(&trail);
    let args = import_args(&repo, &commit);
    trail.ok(&args);
    trail.ok(&["task", "update", "APP-1", "--title", "Changed in Rust"]);
    trail.ok(&["task", "create", "-p", "APP", "-t", "New work"]);
    let old = trail.json(&["task", "show", "APP-1"]);
    let target_file = trail
        .dir
        .join(SOURCE_PATH)
        .join("APP")
        .join(format!("{}.md", old["key"].as_str().unwrap()));
    let bytes = b"An old worktree file";
    fs::create_dir_all(target_file.parent().unwrap()).unwrap();
    fs::write(&target_file, bytes).unwrap();
    let config = fs::read(trail.dir.join(".git/config")).unwrap();
    let writer_state = trail.dir.join(".git/trail");
    fs::remove_dir_all(&writer_state).unwrap();
    let before = trail.git(&["rev-parse", "refs/trail/data"]);
    let objects = trail.git(&["count-objects", "-v"]);
    let preview_args: Vec<_> = args.into_iter().chain(["--dry-run"]).collect();

    let preview = trail.run(&preview_args);
    assert!(
        !writer_state.exists(),
        "preview does not take the writer lock"
    );
    let repeat = trail.run(&args);

    assert_eq!(preview.code, 1);
    assert_eq!(repeat.code, 1);
    assert_eq!(preview.stderr, repeat.stderr);
    assert!(preview.stdout.is_empty() && repeat.stdout.is_empty());
    assert!(
        repeat
            .stderr
            .starts_with("Error: This destination already has Trail data\n")
    );
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);
    assert_eq!(trail.git(&["count-objects", "-v"]), objects);
    assert_eq!(fs::read(trail.dir.join(".git/config")).unwrap(), config);
    // A refused publish can create local lock state, but cannot change the work.
    assert_eq!(fs::read(target_file).unwrap(), bytes);
}

#[test]
fn both_modes_refuse_a_destination_with_independent_rust_data() {
    let trail = Trail::initialized();
    let (repo, commit) = source(&trail);
    trail.ok(&["project", "create", "APP", "--name", "Independent"]);
    let before = trail.git(&["rev-parse", "refs/trail/data"]);
    let objects = trail.git(&["count-objects", "-v"]);
    let args = import_args(&repo, &commit);
    let preview_args: Vec<_> = args.into_iter().chain(["--dry-run"]).collect();

    let preview = trail.run(&preview_args);
    let publish = trail.run(&args);

    assert_eq!(preview.code, 1);
    assert_eq!(publish.code, 1);
    assert_eq!(preview.stderr, publish.stderr);
    assert!(
        publish
            .stderr
            .starts_with("Error: This destination already has Trail data\n")
    );
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);
    assert_eq!(trail.git(&["count-objects", "-v"]), objects);
}

#[test]
fn multi_hop_aliases_and_relations_resolve_to_an_archived_task_in_its_original_state() {
    let trail = Trail::initialized();
    let (repo, _) = source(&trail);
    let app = repo.join(SOURCE_PATH).join("APP");
    fs::create_dir(app.join("archive")).unwrap();
    fs::write(
        app.join("APP-1.md"),
        with_fields(LEGACY_TASK, "related: [OLD-1]"),
    )
    .unwrap();
    let archived = LEGACY_TASK
        .replace("Verify the release", "Retired work")
        .replace("status: IN PROGRESS", "status: NEEDS REVIEW")
        .replace("Confirm the shipped files.", "See OLD-1 and APP-1. Café.");
    fs::write(app.join("archive/APP-3.md"), archived).unwrap();
    add_move(&repo, "OLD-1", "MID-2");
    add_move(&repo, "MID-2", "APP-3");
    let commit = commit_source(&trail, &repo);
    let args = import_args(&repo, &commit);
    let preview_args: Vec<_> = args.into_iter().chain(["--dry-run"]).collect();

    let preview = trail.json(&preview_args);
    let text = trail.ok(&preview_args);
    let publish = trail.json(&args);

    assert_eq!(preview["counts"], publish["counts"]);
    assert!(text.contains("Tasks: 2 (including 1 archived)."));
    assert!(text.contains("Moved keys: 2."));
    assert_eq!(publish["counts"]["tasks"], 2);
    assert_eq!(publish["counts"]["archived_tasks"], 1);
    assert_eq!(publish["counts"]["moved_keys"], 2);
    let task = trail.json(&["task", "show", "APP-3"]);
    assert_eq!(task["status"], "NEEDS REVIEW");
    assert_eq!(task["body"], "See OLD-1 and APP-1. Café.\n");
    for alias in ["OLD-1", "MID-2"] {
        assert_eq!(trail.json(&["task", "show", alias])["id"], task["id"]);
    }
    assert_eq!(
        trail.json(&["task", "show", "APP-1"])["related"],
        json!([task["key"]])
    );
    let history = trail.json(&["task", "history", "APP-3"]);
    assert_eq!(
        history[0]["provenance"],
        json!({"commit": commit, "path": ".trail/tasks/APP/archive/APP-3.md"})
    );
    let store = Store::open(trail.backend()).unwrap();
    let id = task["id"].as_str().unwrap().parse().unwrap();
    let log = store
        .snapshot()
        .unwrap()
        .log(EntityType::Task, id)
        .unwrap()
        .unwrap();
    let create: Value = serde_json::from_slice(log.records().first().as_bytes()).unwrap();
    assert_eq!(
        create["payload"]["fields"]["legacy_keys"],
        json!(["APP-3", "MID-2", "OLD-1"])
    );
}

#[test]
fn both_modes_refuse_a_move_cycle_or_missing_terminal_before_writing() {
    for (terminal, diagnosis) in [
        ("OLD-1", "reaches a cycle"),
        ("APP-99", "ends at missing task `APP-99`"),
    ] {
        let trail = Trail::initialized();
        let (repo, _) = source(&trail);
        add_move(&repo, "OLD-1", "MID-2");
        add_move(&repo, "MID-2", terminal);
        let commit = commit_source(&trail, &repo);
        let before = trail.git(&["rev-parse", "refs/trail/data"]);
        let objects = trail.git(&["count-objects", "-v"]);
        let writers = trail.dir.join(".git/trail");
        fs::remove_dir_all(&writers).unwrap();
        let args = import_args(&repo, &commit);
        let preview_args: Vec<_> = args.into_iter().chain(["--dry-run"]).collect();

        let preview = trail.run(&preview_args);
        let publish = trail.run(&args);

        assert_eq!(preview.code, 1);
        assert_eq!(publish.code, 1);
        assert_eq!(preview.stderr, publish.stderr);
        assert!(publish.stderr.contains(diagnosis), "{}", publish.stderr);
        assert!(publish.stderr.contains(".trail/tasks/MID/MID-2.moved"));
        assert!(preview.stdout.is_empty() && publish.stdout.is_empty());
        assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);
        assert_eq!(trail.git(&["count-objects", "-v"]), objects);
        assert!(!writers.exists());
        assert!(!trail.dir.join(SOURCE_PATH).exists());
    }
}

#[test]
fn non_printable_or_non_ascii_legacy_people_are_refused_before_trimming() {
    for (field, original, raw) in [
        ("assignee", "Alex Owner", r#""\u00a0UNASSIGNED""#),
        ("assignee", "Alex Owner", r#""\tUNASSIGNED""#),
        ("reporter", "Terry Reporter", "Café Reporter"),
    ] {
        let trail = Trail::initialized();
        let (repo, _) = source(&trail);
        let path = repo.join(SOURCE_PATH).join("APP/APP-1.md");
        let task = LEGACY_TASK.replace(&format!("{field}: {original}"), &format!("{field}: {raw}"));
        fs::write(path, task).unwrap();
        let commit = commit_source(&trail, &repo);
        let args = import_args(&repo, &commit);
        let preview_args: Vec<_> = args.into_iter().chain(["--dry-run"]).collect();
        let before = trail.git(&["rev-parse", "refs/trail/data"]);
        let objects = trail.git(&["count-objects", "-v"]);

        let preview = trail.run(&preview_args);
        let publish = trail.run(&args);

        assert_eq!(preview.code, 1, "{field}: {raw}");
        assert_eq!(publish.code, 1);
        assert_eq!(preview.stderr, publish.stderr);
        assert!(publish.stderr.contains(".trail/tasks/APP/APP-1.md"));
        assert!(
            publish
                .stderr
                .contains(&format!("`{field}` must contain only printable ASCII"))
        );
        assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);
        assert_eq!(trail.git(&["count-objects", "-v"]), objects);
        assert!(!trail.dir.join(SOURCE_PATH).exists());
    }
}

#[test]
fn the_legacy_person_rule_does_not_limit_the_git_author_or_task_text() {
    let trail = Trail::initialized();
    let (repo, _) = source(&trail);
    let path = repo.join(SOURCE_PATH).join("APP/APP-1.md");
    let task = LEGACY_TASK
        .replace("Verify the release", "Vérifier la version")
        .replace("Confirm the shipped files.", "Café on APP-1.");
    fs::write(path, task).unwrap();
    let commit = commit_source(&trail, &repo);
    trail.git(&["config", "user.name", "Élodie Author"]);

    trail.ok(&import_args(&repo, &commit));

    let task = trail.json(&["task", "show", "APP-1"]);
    assert_eq!(task["title"], "Vérifier la version");
    assert_eq!(task["body"], "Café on APP-1.\n");
    assert_eq!(
        trail.json(&["task", "history", "APP-1"])[0]["author"]["name"],
        "Élodie Author"
    );
}

#[test]
fn both_modes_refuse_two_spellings_of_the_same_relation_peer() {
    let trail = Trail::initialized();
    let (repo, _) = source(&trail);
    let path = repo.join(SOURCE_PATH).join("APP/APP-1.md");
    add_move(&repo, "OLD-1", "APP-1");
    fs::write(path, with_fields(LEGACY_TASK, "related: [APP-1, OLD-1]")).unwrap();
    let commit = commit_source(&trail, &repo);
    let before = trail.git(&["rev-parse", "refs/trail/data"]);
    let args = import_args(&repo, &commit);
    let preview_args: Vec<_> = args.into_iter().chain(["--dry-run"]).collect();

    let preview = trail.run(&preview_args);
    let publish = trail.run(&args);

    assert_eq!(preview.code, 1);
    assert_eq!(publish.code, 1);
    assert_eq!(preview.stderr, publish.stderr);
    assert!(
        publish
            .stderr
            .starts_with("Error: The `related` list repeats task `OLD-1`\n")
    );
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);
    assert!(!trail.dir.join(SOURCE_PATH).exists());
}
