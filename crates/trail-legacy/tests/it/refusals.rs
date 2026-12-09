use std::os::unix::fs::symlink;

use trail_legacy::{DataError, Error};

use super::*;

#[test]
fn exact_source_selection_works_in_a_jj_workspace() {
    let fixture = Fixture::new();
    let repository = fixture.jj_repo("legacy-jj", false);
    fs::create_dir_all(repository.join("APP")).unwrap();
    fs::write(repository.join("APP/APP-1.md"), include_str!("task.md")).unwrap();
    fixture.jj(&repository, &["commit", "-m", "legacy task snapshot"]);
    let parent = fixture.jj(
        &repository,
        &[
            "--ignore-working-copy",
            "log",
            "-G",
            "-r",
            "@-",
            "-T",
            "commit_id",
        ],
    );
    let commit = String::from_utf8(parent.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap();

    let snapshot = read(&repository, commit, Path::new(".")).unwrap();

    assert_eq!(snapshot.tasks().len(), 1);
}

#[test]
fn an_artifact_outside_the_known_legacy_layout_is_not_ignored() {
    let fixture = Fixture::new();
    let repository = fixture.git_repo("legacy");
    let path = "work/tasks/README.md";
    fs::create_dir_all(repository.join("work/tasks/APP")).unwrap();
    fs::write(
        repository.join("work/tasks/APP/APP-1.md"),
        include_str!("task.md"),
    )
    .unwrap();
    fs::write(repository.join(path), "Not a legacy task").unwrap();
    let commit = commit(&fixture, &repository, "unsupported file");

    assert!(
        matches!(read(&repository, commit, Path::new("work/tasks")), Err(Error::Layout(wrong)) if wrong.as_str() == path)
    );
    assert!(
        matches!(read(&repository, commit, Path::new(".")), Err(Error::Layout(wrong)) if wrong.as_str() == "work")
    );
}

#[test]
fn an_out_of_range_git_time_does_not_hide_an_unusable_catalog() {
    let fixture = Fixture::new();
    let repository = fixture.git_repo("legacy");
    fs::create_dir(repository.join("APP")).unwrap();
    fs::write(repository.join("APP/APP-1.md"), include_str!("task.md")).unwrap();
    commit(&fixture, &repository, "valid catalog");

    let invalid = commit_with_time(&fixture, &repository, "unreadable");
    assert!(matches!(
        read(&repository, invalid, Path::new(".")),
        Err(Error::Git(_))
    ));
    let out_of_range = commit_with_time(&fixture, &repository, "253402300800");
    assert!(matches!(
        read(&repository, out_of_range, Path::new(".")),
        Err(Error::CommitTime { commit, .. }) if commit == out_of_range
    ));

    fs::write(repository.join("APP/wrong.md"), "Wrong layout").unwrap();
    commit(&fixture, &repository, "unusable catalog");
    let out_of_range = commit_with_time(&fixture, &repository, "253402300800");
    assert!(matches!(
        read(&repository, out_of_range, Path::new(".")),
        Err(Error::Layout(path)) if path.as_str() == "APP/wrong.md"
    ));
}

fn commit_with_time(fixture: &Fixture, repository: &Path, time: &str) -> ObjectId {
    let output = fixture.git(repository, &["rev-parse", "HEAD^{tree}"]);
    let tree = std::str::from_utf8(&output.stdout).unwrap().trim();
    let name = "raw-commit";
    let file = repository.join(name);
    fs::write(
        &file,
        format!("tree {tree}\nauthor Test <test@example.com> 0 +0000\ncommitter Test <test@example.com> {time} +0000\n\nSnapshot\n"),
    )
    .unwrap();
    let output = fixture.git(
        repository,
        &["hash-object", "--literally", "-w", "-t", "commit", name],
    );
    fs::remove_file(file).unwrap();
    std::str::from_utf8(&output.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

#[test]
fn an_unsafe_path_or_a_symlink_in_the_selected_tree_is_refused() {
    let fixture = Fixture::new();
    let repository = fixture.git_repo("legacy");
    fs::create_dir(repository.join("APP")).unwrap();
    fs::write(repository.join("APP/APP-1.md"), include_str!("task.md")).unwrap();
    symlink("APP-1.md", repository.join("APP/APP-2.md")).unwrap();
    let commit = commit(&fixture, &repository, "task symlink");

    assert!(matches!(
        read(&repository, commit, Path::new("APP/..")),
        Err(Error::InvalidPath(_))
    ));
    assert!(
        matches!(read(&repository, commit, Path::new(".")), Err(Error::Layout(path)) if path.as_str() == "APP/APP-2.md")
    );
}

#[test]
fn a_git_child_with_a_control_character_has_no_source_path() {
    let fixture = Fixture::new();
    let repository = fixture.git_repo("legacy");
    fs::create_dir(repository.join("APP")).unwrap();
    fs::write(
        repository.join("APP/APP-1\u{0085}.md"),
        include_str!("task.md"),
    )
    .unwrap();
    let commit = commit(&fixture, &repository, "task with an unsafe file name");

    assert!(
        matches!(read(&repository, commit, Path::new(".")), Err(Error::Layout(path)) if path.as_str() == "APP")
    );
}

#[test]
fn duplicate_keys_are_refused_across_the_archive_or_moved_records() {
    for (path, text) in [
        ("APP/archive/APP-1.md", include_str!("task.md")),
        ("APP/APP-1.moved", "DOCS-1\n"),
    ] {
        let fixture = Fixture::new();
        let repository = fixture.git_repo("legacy");
        fs::create_dir_all(repository.join("APP/archive")).unwrap();
        fs::write(repository.join("APP/APP-1.md"), include_str!("task.md")).unwrap();
        fs::write(repository.join(path), text).unwrap();
        let commit = commit(&fixture, &repository, "duplicate key");

        assert!(matches!(
            read(&repository, commit, Path::new(".")),
            Err(Error::Duplicate { .. })
        ));
    }
}

#[test]
fn an_archive_cannot_contain_a_move_file() {
    let fixture = Fixture::new();
    let repository = fixture.git_repo("legacy");
    let path = "APP/archive/APP-1.moved";
    fs::create_dir_all(repository.join("APP/archive")).unwrap();
    fs::write(repository.join(path), "APP-2\n").unwrap();
    let commit = commit(&fixture, &repository, "misplaced move");

    assert!(
        matches!(read(&repository, commit, Path::new(".")), Err(Error::Layout(wrong)) if wrong.as_str() == path)
    );
}

#[test]
fn an_archived_child_refuses_an_absent_or_unarchived_parent() {
    for parent_exists in [false, true] {
        let fixture = Fixture::new();
        let repository = fixture.git_repo("legacy");
        fs::create_dir_all(repository.join("APP/archive/APP-1")).unwrap();
        let child = include_str!("task.md").replace("kind: TASK", "kind: SUBTASK");
        let path = "APP/archive/APP-1/APP-2.md";
        fs::write(repository.join(path), child).unwrap();
        if parent_exists {
            fs::write(repository.join("APP/APP-1.md"), include_str!("task.md")).unwrap();
        }
        let commit = commit(&fixture, &repository, "subtask without its archived parent");

        assert!(
            matches!(read(&repository, commit, Path::new(".")), Err(Error::Data { path: wrong, source: DataError::Placement }) if wrong.as_str() == path)
        );
    }
}
