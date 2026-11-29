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

#[test]
fn each_refusal_names_the_repository_and_what_trail_supports() {
    let path = std::path::PathBuf::from("/work/repo/.git");
    let cases = [
        (
            Refusal::Reftable(path.clone()),
            "The repository at /work/repo/.git stores its refs in the reftable format. Trail supports only the files format. Convert it with `git refs migrate --ref-format=files`.",
        ),
        (
            Refusal::ObjectFormat {
                path: path.clone(),
                format: "sha256".to_owned(),
            },
            "The repository at /work/repo/.git uses the sha256 object format. Trail supports only SHA-1.",
        ),
        (
            Refusal::Config {
                path,
                source: "bad".into(),
            },
            "Trail cannot read this Git configuration file: /work/repo/.git",
        ),
    ];
    for (refusal, message) in cases {
        assert_eq!(refusal.to_string(), message);
    }
}
