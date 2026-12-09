#![allow(clippy::unwrap_used)]

mod refusals;

use std::{fs, path::Path};

use trail_legacy::read;
use trail_object_id::ObjectId;
use trail_testkit::Fixture;

fn commit(fixture: &Fixture, repository: &Path, message: &str) -> ObjectId {
    fixture.git(repository, &["add", "-A"]);
    fixture.git(repository, &["commit", "-qm", message]);
    let output = fixture.git(repository, &["rev-parse", "HEAD"]);
    String::from_utf8(output.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

#[test]
fn the_explicit_commit_keeps_a_task_path_that_head_removed() {
    let fixture = Fixture::new();
    let repository = fixture.git_repo("legacy");
    let root = repository.join(".trail/tasks/APP");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("APP-1.md"), include_str!("task.md")).unwrap();
    let source = commit(&fixture, &repository, "add legacy task");
    fs::remove_dir_all(&root).unwrap();
    commit(&fixture, &repository, "remove legacy task");

    let snapshot = read(&repository, source, Path::new(".trail/tasks")).unwrap();

    assert_eq!(snapshot.commit(), source);
    assert_eq!(snapshot.root().as_str(), ".trail/tasks");
    assert_eq!(snapshot.tasks().next().unwrap().title.as_str(), "First");
}

#[test]
fn only_the_selected_blob_supplies_task_fields() {
    let fixture = Fixture::new();
    let repository = fixture.git_repo("legacy");
    let root = repository.join("APP");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("APP-1.md"), include_str!("task.md")).unwrap();
    let source = commit(&fixture, &repository, "add legacy task");
    fs::write(root.join("APP-1.md"), "uncommitted replacement").unwrap();

    let snapshot = read(&repository, source, Path::new(".")).unwrap();
    let titles: Vec<_> = snapshot.tasks().map(|task| task.title.as_str()).collect();
    assert_eq!(titles, ["First"]);
    assert_eq!(snapshot.projects().len(), 1);
    assert_eq!(snapshot.projects()[0].path.as_str(), "APP");
    assert!(snapshot.projects()[0].metadata.is_none());
    let committed = fixture.git(&repository, &["show", "-s", "--format=%ct", "HEAD"]);
    let seconds: i64 = String::from_utf8(committed.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_eq!(snapshot.commit_time().as_second(), seconds);
}

#[test]
fn an_empty_legacy_description_stays_empty_with_or_without_activity() {
    let fixture = Fixture::new();
    let repository = fixture.git_repo("legacy");
    let app = repository.join("APP");
    fs::create_dir(&app).unwrap();
    let bodyless = include_str!("task.md")
        .strip_suffix("Original description.\n")
        .unwrap();
    fs::write(app.join("APP-1.md"), bodyless).unwrap();
    // Legacy task update appends this section directly after an empty description.
    let activity = "---\n\n# Activity Log\n\n## 2026-03-24T12:00:00.000Z\n\n- **assignee**: Someone → UNASSIGNED\n";
    fs::write(app.join("APP-2.md"), format!("{bodyless}{activity}")).unwrap();
    let source = commit(&fixture, &repository, "tasks without descriptions");

    let snapshot = read(&repository, source, Path::new(".")).unwrap();

    assert_eq!(snapshot.tasks().count(), 2);
    for task in snapshot.tasks() {
        assert_eq!(task.body.as_str(), "", "{}", task.key.as_str());
    }
}

#[test]
fn generated_activity_is_removed_without_truncating_a_markdown_lookalike() {
    let fixture = Fixture::new();
    let repository = fixture.git_repo("legacy");
    fs::create_dir(repository.join("APP")).unwrap();
    let document = include_str!("task.md");
    let body =
        "Original description.  \n\n---\n\n# Activity Log\n\nThis heading belongs to the task.\n";
    let generated = "\n---\n\n# Activity Log\n\n## 2026-03-24T12:00:00.000Z\n\n- **status**: NEEDS REVIEW → NOT STARTED\n";
    let legacy_body = document
        .replace("Original description.\n", &format!("{body}{generated}"))
        .replace('\n', "\r\n");
    fs::write(repository.join("APP/APP-1.md"), legacy_body).unwrap();
    let source = commit(&fixture, &repository, "legacy body and history");
    let snapshot = read(&repository, source, Path::new(".")).unwrap();
    assert_eq!(snapshot.tasks().next().unwrap().body.as_str(), body);
}

#[test]
fn a_git_replacement_cannot_change_what_the_source_sha_names() {
    let fixture = Fixture::new();
    let repository = fixture.git_repo("legacy");
    fs::create_dir(repository.join("APP")).unwrap();
    let path = repository.join("APP/APP-1.md");
    let task = include_str!("task.md");
    fs::write(&path, task).unwrap();
    let source = commit(&fixture, &repository, "add task");
    fs::write(&path, task.replace("First", "Replacement")).unwrap();
    let replacement = commit(&fixture, &repository, "change task");
    fixture.git(
        &repository,
        &["replace", &source.to_string(), &replacement.to_string()],
    );
    let snapshot = read(&repository, source, Path::new(".")).unwrap();
    assert_eq!(snapshot.tasks().next().unwrap().title.as_str(), "First");
}

#[test]
fn moved_keys_keep_chains_and_unresolved_targets() {
    let fixture = Fixture::new();
    let repository = fixture.git_repo("legacy");
    fs::create_dir(repository.join("APP")).unwrap();
    fs::write(repository.join("APP/APP-1.moved"), "APP-2\n").unwrap();
    fs::write(repository.join("APP/APP-2.moved"), "DOCS-12\n").unwrap();
    let source = commit(&fixture, &repository, "legacy moved records");

    let snapshot = read(&repository, source, Path::new(".")).unwrap();
    assert_eq!(
        snapshot
            .moves()
            .iter()
            .map(|entry| (
                entry.old.as_str(),
                entry.target.as_str(),
                entry.path.as_str()
            ))
            .collect::<Vec<_>>(),
        [
            ("APP-1", "APP-2", "APP/APP-1.moved"),
            ("APP-2", "DOCS-12", "APP/APP-2.moved")
        ]
    );
}

#[test]
fn project_metadata_uses_its_file_and_preserves_its_body() {
    let fixture = Fixture::new();
    let repository = fixture.git_repo("legacy");
    fs::create_dir(repository.join("APP")).unwrap();
    fs::write(repository.join("APP/PROJECT.md"), "---\nkey: APP\nname: Application\ndescription: User-facing work\nwhen_to_read: Use for releases\nstatus: paused\ncreated_at: 2026-03-24T12:00:00+02:00\n---\n\n# Application\n\nPurpose.\n").unwrap();
    let source = commit(&fixture, &repository, "legacy project metadata");

    let snapshot = read(&repository, source, Path::new(".")).unwrap();
    let project = snapshot.projects().first().unwrap();
    assert_eq!(project.path.as_str(), "APP/PROJECT.md");
    let metadata = project.metadata.as_ref().unwrap();
    assert_eq!(metadata.name.as_str(), "Application");
    assert_eq!(metadata.status.as_str(), "paused");
    assert_eq!(metadata.created_at, "2026-03-24T10:00:00Z".parse().unwrap());
    assert_eq!(metadata.body.as_str(), "\n# Application\n\nPurpose.\n");
}

#[test]
fn archived_tasks_keep_their_state_hierarchy_and_relation_targets() {
    let fixture = Fixture::new();
    let repository = fixture.git_repo("legacy");
    fs::create_dir_all(repository.join("APP/archive/APP-1")).unwrap();
    let task = include_str!("task.md");
    let child = task
        .replace("kind: TASK", "kind: SUBTASK")
        .replace("NOT STARTED", "NEEDS REVIEW");
    fs::write(repository.join("APP/archive/APP-1.md"), task).unwrap();
    fs::write(repository.join("APP/archive/APP-1/APP-2.md"), child).unwrap();
    fs::write(
        repository.join("APP/APP-3.md"),
        task.replacen("updated_at:", "related: [APP-1, APP-2]\nupdated_at:", 1),
    )
    .unwrap();
    let source = commit(&fixture, &repository, "legacy archived work");

    let snapshot = read(&repository, source, Path::new(".")).unwrap();
    assert_eq!(snapshot.tasks().count(), 3);
    let families = snapshot.projects()[0].families();
    assert_eq!(families.len(), 2);
    let [live, archived] = families else {
        panic!("expected live and archived families")
    };
    assert_eq!(archived.task().key.as_str(), "APP-1");
    assert!(archived.task().archived);
    let [child] = archived.children() else {
        panic!("expected one archived child")
    };
    assert_eq!(child.key.as_str(), "APP-2");
    assert_eq!(child.path.as_str(), "APP/archive/APP-1/APP-2.md");
    assert!(child.archived);
    assert_eq!(child.status.as_str(), "NEEDS REVIEW");
    assert!(live.children().is_empty());
    let live = live.task();
    assert_eq!(live.key.as_str(), "APP-3");
    assert_eq!(
        live.related
            .iter()
            .map(trail_legacy::LegacyKey::as_str)
            .collect::<Vec<_>>(),
        ["APP-1", "APP-2"]
    );
}
