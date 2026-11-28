// SPDX-License-Identifier: AGPL-3.0-only

use std::path::Path;

use trail_discover::{Location, discover};
use trail_testkit::Fixture;

fn subdir(repo: &Path) -> std::path::PathBuf {
    let start = repo.join("a/b");
    std::fs::create_dir_all(&start).unwrap();
    start
}

#[test]
fn plain_git_from_a_subdirectory() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("plain");
    assert_eq!(
        discover(&subdir(&repo)).unwrap(),
        Location {
            git_dir: repo.join(".git"),
            common_dir: repo.join(".git"),
            work_tree: Some(repo),
        }
    );
}

#[test]
fn git_worktree_from_a_subdirectory() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("main");
    let worktree = fixture.git_worktree(&repo, "linked");
    assert_eq!(
        discover(&subdir(&worktree)).unwrap(),
        Location {
            git_dir: repo.join(".git/worktrees/linked"),
            common_dir: repo.join(".git"),
            work_tree: Some(worktree),
        }
    );
}

#[test]
fn bare_git_from_a_subdirectory_has_no_working_tree() {
    let fixture = Fixture::new();
    let repo = fixture.bare_repo("bare.git");
    assert_eq!(
        discover(&subdir(&repo)).unwrap(),
        Location {
            git_dir: repo.clone(),
            common_dir: repo,
            work_tree: None,
        }
    );
}

#[test]
fn non_colocated_jj_from_a_subdirectory() {
    let fixture = Fixture::new();
    let repo = fixture.jj_repo("internal", false);
    let store = repo.join(".jj/repo/store/git");
    assert_eq!(
        discover(&subdir(&repo)).unwrap(),
        Location {
            git_dir: store.clone(),
            common_dir: store,
            work_tree: Some(repo),
        }
    );
}

#[test]
fn secondary_jj_workspace_uses_shared_git_and_its_own_working_tree() {
    let fixture = Fixture::new();
    let repo = fixture.jj_repo("internal", false);
    let secondary = fixture.jj_workspace(&repo, "second");
    let store = repo.join(".jj/repo/store/git");
    assert_eq!(
        discover(&subdir(&secondary)).unwrap(),
        Location {
            git_dir: store.clone(),
            common_dir: store,
            work_tree: Some(secondary),
        }
    );
}

#[test]
fn colocated_jj_from_a_subdirectory() {
    let fixture = Fixture::new();
    let repo = fixture.jj_repo("colocated", true);
    assert_eq!(
        discover(&subdir(&repo)).unwrap(),
        Location {
            git_dir: repo.join(".git"),
            common_dir: repo.join(".git"),
            work_tree: Some(repo),
        }
    );
}

#[test]
fn secondary_colocated_jj_workspace_uses_its_git_worktree() {
    let fixture = Fixture::new();
    let repo = fixture.jj_repo("colocated", true);
    let worktree = fixture.jj_workspace(&repo, "second");
    assert_eq!(
        discover(&subdir(&worktree)).unwrap(),
        Location {
            git_dir: repo.join(".git/worktrees/second"),
            common_dir: repo.join(".git"),
            work_tree: Some(worktree),
        }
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
