use std::path::Path;

use trail_repository::open;
use trail_testkit::Fixture;

fn subdir(repo: &Path) -> std::path::PathBuf {
    let start = repo.join("a/b");
    std::fs::create_dir_all(&start).unwrap();
    start
}

fn assert_location(start: &Path, git_dir: &Path, common_dir: &Path, work_tree: Option<&Path>) {
    let location = open(&subdir(start)).unwrap();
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
fn a_visible_git_root_hides_an_unreadable_outer_jj_path() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("inner");
    std::os::unix::fs::symlink(".jj", fixture.root().join(".jj")).unwrap();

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
        let location = open(&start).unwrap();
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
        matches!(open(&start), Err(trail_repository::Error::NotRepository(path)) if path == start)
    );
}

#[test]
fn each_error_names_the_path_and_what_failed() {
    use std::io;
    use trail_repository::Error;

    let path = std::path::PathBuf::from("/work/repo");
    let cases = [
        (
            Error::NotRepository(path.clone()),
            "Not in a Git repository: /work/repo",
        ),
        (
            Error::GitDir {
                path: path.clone(),
                source: "bad".into(),
            },
            "`GIT_DIR` doesn't name a Git repository: /work/repo",
        ),
        (
            Error::Search {
                path: path.clone(),
                source: "bad".into(),
            },
            "Couldn't look for a Git repository from /work/repo",
        ),
        (
            Error::Untrusted {
                path: path.clone(),
                source: "bad".into(),
            },
            "Trail can't use a repository that another user owns: /work/repo",
        ),
        (
            Error::Open {
                path: path.clone(),
                source: "bad".into(),
            },
            "Couldn't open the Git repository: /work/repo",
        ),
        (
            Error::Io {
                path,
                source: io::Error::other("bad"),
            },
            "Couldn't access /work/repo",
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn a_jj_workspace_inside_a_git_repository_is_its_own_repository() {
    let fixture = Fixture::new();
    let outer = fixture.git_repo("outer");
    fixture.jj(&outer, &["git", "init", "--no-colocate", "inner"]);
    let inner = outer.join("inner");
    let store = inner.join(".jj/repo/store/git");
    assert_location(&inner, &store, &store, Some(&inner));
}

#[test]
fn a_git_file_that_leads_nowhere_stops_the_search_as_git_does() {
    let fixture = Fixture::new();
    let outer = fixture.git_repo("outer");
    for broken in ["gitdir: /nowhere\n", "not a link\n"] {
        let inner = subdir(&outer);
        let link = inner.join(".git");
        std::fs::write(&link, broken).unwrap();

        let error = open(&inner).unwrap_err();

        assert!(
            matches!(&error, trail_repository::Error::BrokenGitFile(path) if *path == link),
            "{error:?}"
        );
        std::fs::remove_file(link).unwrap();
    }
}

#[test]
fn a_git_file_above_a_jj_workspace_is_hidden_by_it() {
    let fixture = Fixture::new();
    let outer = fixture.root().join("outer");
    std::fs::create_dir(&outer).unwrap();
    std::fs::write(outer.join(".git"), "gitdir: /nowhere\n").unwrap();
    fixture.jj(&outer, &["git", "init", "--no-colocate", "inner"]);
    let inner = outer.join("inner");
    let store = inner.join(".jj/repo/store/git");
    assert_location(&inner, &store, &store, Some(&inner));
}
