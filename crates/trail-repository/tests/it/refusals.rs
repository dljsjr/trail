use trail_repository::{Error, open};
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
    let result = open(&worktree);
    assert!(matches!(result, Err(Error::Reftable(path)) if path == repo.join(".git")));
}

#[test]
fn refuses_sha256_before_opening_repository() {
    let fixture = Fixture::new();
    fixture.git(
        fixture.root(),
        &["init", "-q", "--object-format=sha256", "repo"],
    );
    let repo = fixture.root().join("repo");
    let result = open(&repo);
    assert!(matches!(result, Err(Error::ObjectFormat { path, format })
            if path == repo.join(".git") && format == "sha256"));
}

#[test]
fn each_refusal_names_the_repository_and_what_trail_supports() {
    let path = std::path::PathBuf::from("/work/repo/.git");
    let cases = [
        (
            Error::Reftable(path.clone()),
            "The repository at /work/repo/.git uses reftable refs, which Trail doesn't support",
        ),
        (
            Error::ObjectFormat {
                path: path.clone(),
                format: "sha256".to_owned(),
            },
            "The repository at /work/repo/.git uses the sha256 object format, which Trail doesn't support",
        ),
        (
            Error::Config {
                path,
                source: "bad".into(),
            },
            "Couldn't read the Git config file: /work/repo/.git",
        ),
    ];
    for (refusal, message) in cases {
        assert_eq!(refusal.to_string(), message);
    }
}
