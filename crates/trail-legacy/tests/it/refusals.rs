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

    assert_eq!(snapshot.tasks().count(), 1);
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
fn task_filenames_require_the_checked_folder_prefix_and_nonempty_digits() {
    let fixture = Fixture::new();
    let repository = fixture.git_repo("legacy");
    let task = include_str!("task.md");
    for (path, refused_path, expected_key) in [
        ("APP1/APP1-1.md", "APP1", None),
        ("APP/DOCS-1.md", "APP/DOCS-1.md", None),
        ("APP/APP-.md", "APP/APP-.md", Some("APP-")),
        ("APP/APP-1Z.md", "APP/APP-1Z.md", Some("APP-1Z")),
    ] {
        let file = repository.join(path);
        let directory = file.parent().unwrap();
        fs::create_dir(directory).unwrap();
        fs::write(&file, task).unwrap();
        let commit = commit(&fixture, &repository, "invalid legacy task filename");
        let error = read(&repository, commit, Path::new(".")).unwrap_err();
        match expected_key {
            None => {
                assert!(matches!(error, Error::Layout(wrong) if wrong.as_str() == refused_path))
            }
            Some(expected) => assert!(
                matches!(error, Error::Data { path: wrong, source: DataError::Key(key) } if wrong.as_str() == refused_path && key == expected)
            ),
        }
        fs::remove_dir_all(directory).unwrap();
    }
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
fn duplicate_task_keys_precede_parent_refusals_which_precede_duplicate_moves() {
    let fixture = Fixture::new();
    let repository = fixture.git_repo("legacy");
    let task = include_str!("task.md");
    let child_path = "APP/APP-1/APP-2.md";
    fs::create_dir_all(repository.join("APP/APP-1")).unwrap();
    fs::create_dir_all(repository.join("APP/archive")).unwrap();
    fs::write(
        repository.join(child_path),
        task.replace("kind: TASK", "kind: SUBTASK"),
    )
    .unwrap();
    fs::write(repository.join("APP/APP-3.md"), task).unwrap();
    fs::write(repository.join("APP/APP-3.moved"), "APP-2\n").unwrap();
    let duplicate = repository.join("APP/archive/APP-3.md");
    fs::write(&duplicate, task).unwrap();
    let duplicate_task = commit(&fixture, &repository, "duplicate task and broken parent");
    assert!(matches!(
        read(&repository, duplicate_task, Path::new(".")),
        Err(Error::Duplicate { first, second }) if first.as_str() == "APP/APP-3.md" && second.as_str() == "APP/archive/APP-3.md"
    ));
    fs::remove_file(duplicate).unwrap();
    let broken_parent = commit(&fixture, &repository, "broken parent and duplicate move");
    assert!(matches!(
        read(&repository, broken_parent, Path::new(".")),
        Err(Error::Data { path, source: DataError::Placement }) if path.as_str() == child_path
    ));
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
