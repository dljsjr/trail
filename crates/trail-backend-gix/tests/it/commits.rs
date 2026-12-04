use std::{io::Write, path::Path, process::Stdio};

use trail_backend_gix::{Commit, Git};
use trail_fsync::Durability;
use trail_object_id::ObjectId;
use trail_testkit::Fixture;

/// Stores `bytes` as a commit object with none of Git's checks.
fn hash_commit(fixture: &Fixture, repo: &Path, bytes: &str) -> ObjectId {
    let mut child = fixture
        .command("git", repo)
        .args([
            "hash-object",
            "-t",
            "commit",
            "-w",
            "--literally",
            "--stdin",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(bytes.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

fn open(repo: &Path) -> Git {
    let checked = trail_repo_check::check(trail_discover::discover(repo).unwrap()).unwrap();
    Git::open(&checked, Durability::Off).unwrap()
}

fn head(fixture: &Fixture, repo: &Path, revision: &str) -> ObjectId {
    let output = fixture.git(repo, &["rev-parse", revision]);
    String::from_utf8(output.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

#[test]
fn a_commit_that_git_made_is_read_with_its_tree_and_both_parents() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    let first = head(&fixture, &repo, "HEAD");
    fixture.git(&repo, &["commit", "-q", "--allow-empty", "-m", "second"]);
    let second = head(&fixture, &repo, "HEAD");
    let tree = head(&fixture, &repo, "HEAD^{tree}");
    let signed = format!(
        "tree {tree}\nparent {first}\nparent {second}\n\
         author A <a@example.com> 0 +0000\ncommitter A <a@example.com> 0 +0000\n\
         encoding ISO-8859-1\ngpgsig -----BEGIN PGP SIGNATURE-----\n parent {first}\n \
         -----END PGP SIGNATURE-----\n\nmessage\nparent {first}\n"
    );

    let commit = hash_commit(&fixture, &repo, &signed);

    assert_eq!(
        open(&repo).commit(commit).unwrap(),
        Commit {
            tree,
            parents: vec![first, second],
        }
    );
}

#[test]
fn a_commit_with_a_malformed_parent_is_refused_and_not_read_without_it() {
    let fixture = Fixture::new();
    let repo = fixture.git_repo("repo");
    let tree = head(&fixture, &repo, "HEAD^{tree}");
    let damaged = format!(
        "tree {tree}\nparent not-an-id\n\
         author A <a@example.com> 0 +0000\ncommitter A <a@example.com> 0 +0000\n\nmessage\n"
    );
    let commit = hash_commit(&fixture, &repo, &damaged);

    let error = open(&repo).commit(commit).unwrap_err();

    assert_eq!(
        error.to_string(),
        format!("Couldn't read Git commit {commit}")
    );
}
