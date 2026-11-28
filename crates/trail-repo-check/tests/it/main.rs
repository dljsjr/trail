// SPDX-License-Identifier: AGPL-3.0-only

use trail_discover::discover;
use trail_repo_check::{Refusal, check};
use trail_testkit::Fixture;

#[test]
fn refuses_reftable_in_the_worktree_common_directory() {
    let fixture = Fixture::new();
    fixture.git(
        fixture.root(),
        &["init", "-q", "--ref-format=reftable", "repo"],
    );
    let repo = fixture.root().join("repo");
    fixture.git(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
    let worktree = fixture.git_worktree(&repo, "linked");
    let result = check(discover(&worktree).unwrap());
    assert!(matches!(result, Err(Refusal::Reftable(path)) if path == repo.join(".git")));
}

#[test]
fn refuses_sha256_before_opening_repository() {
    let fixture = Fixture::new();
    fixture.git(
        fixture.root(),
        &["init", "-q", "--object-format=sha256", "repo"],
    );
    let repo = fixture.root().join("repo");
    let result = check(discover(&repo).unwrap());
    assert!(matches!(result, Err(Refusal::ObjectFormat { path, format })
            if path == repo.join(".git") && format == "sha256"));
}
