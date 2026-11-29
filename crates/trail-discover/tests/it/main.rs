// SPDX-License-Identifier: AGPL-3.0-only

use std::path::Path;

use trail_discover::discover;
use trail_testkit::Fixture;

fn subdir(repo: &Path) -> std::path::PathBuf {
    let start = repo.join("a/b");
    std::fs::create_dir_all(&start).unwrap();
    start
}

fn assert_location(start: &Path, git_dir: &Path, common_dir: &Path, work_tree: Option<&Path>) {
    let location = discover(&subdir(start)).unwrap();
    assert_eq!(location.git_dir(), git_dir);
    assert_eq!(location.common_dir(), common_dir);
    assert_eq!(location.work_tree(), work_tree);
}

#[test]
fn plain_git_from_a_subdirectory() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("plain");
    assert_location(&repo, &repo.join(".git"), &repo.join(".git"), Some(&repo));
}

#[test]
fn git_worktree_from_a_subdirectory() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("main");
    let worktree = fixture.git_worktree(&repo, "linked");
    assert_location(
        &worktree,
        &repo.join(".git/worktrees/linked"),
        &repo.join(".git"),
        Some(&worktree),
    );
}

#[test]
fn bare_git_from_a_subdirectory_has_no_working_tree() {
    let fixture = Fixture::new();
    let repo = fixture.bare_repo("bare.git");
    assert_location(&repo, &repo, &repo, None);
}

#[test]
fn a_path_inside_the_git_directory_of_a_plain_repository_finds_its_working_tree() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("plain");
    for start in [repo.join(".git"), repo.join(".git/refs/heads")] {
        let location = discover(&start).unwrap();
        assert_eq!(location.git_dir(), repo.join(".git"));
        assert_eq!(location.common_dir(), repo.join(".git"));
        assert_eq!(location.work_tree(), Some(repo.as_path()));
    }
}

#[test]
fn non_colocated_jj_from_a_subdirectory() {
    let fixture = Fixture::new();
    let repo = fixture.jj_repo("internal", false);
    let store = repo.join(".jj/repo/store/git");
    assert_location(&repo, &store, &store, Some(&repo));
}

#[test]
fn secondary_jj_workspace_uses_shared_git_and_its_own_working_tree() {
    let fixture = Fixture::new();
    let repo = fixture.jj_repo("internal", false);
    let secondary = fixture.jj_workspace(&repo, "second");
    let store = repo.join(".jj/repo/store/git");
    assert_location(&secondary, &store, &store, Some(&secondary));
}

#[test]
fn colocated_jj_from_a_subdirectory() {
    let fixture = Fixture::new();
    let repo = fixture.jj_repo("colocated", true);
    assert_location(&repo, &repo.join(".git"), &repo.join(".git"), Some(&repo));
}

#[test]
fn secondary_colocated_jj_workspace_uses_its_git_worktree() {
    let fixture = Fixture::new();
    let repo = fixture.jj_repo("colocated", true);
    let worktree = fixture.jj_workspace(&repo, "second");
    assert_location(
        &worktree,
        &repo.join(".git/worktrees/second"),
        &repo.join(".git"),
        Some(&worktree),
    );
}

#[test]
fn no_repository_is_an_error() {
    let fixture = Fixture::new();
    let start = subdir(fixture.root());
    assert!(
        matches!(discover(&start), Err(trail_discover::Error::NotRepository(path)) if path == start)
    );
}

#[test]
fn each_error_names_the_path_and_what_failed() {
    use std::io;
    use trail_discover::Error;

    let path = std::path::PathBuf::from("/work/repo");
    let cases = [
        (
            Error::NotRepository(path.clone()),
            "There is no Git repository in /work/repo or in any directory above it. Trail keeps its data in a Git repository. Run the command in a Git repository, or name one with `-C <directory>`.",
        ),
        (
            Error::GitLink {
                path: path.clone(),
                source: "bad".into(),
            },
            "Trail cannot read the link to the Git directory: /work/repo",
        ),
        (
            Error::Io {
                path,
                source: io::Error::other("bad"),
            },
            "Trail cannot access this path: /work/repo",
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}
