mod isolation;
mod push;

use std::{fs, path::Path};

use trail_config::{ConfigMatch, PushPermit, compare};
use trail_fsync::Durability;
use trail_git_config::{ConfiguredRemote, GitConfig};
use trail_layout::RemoteName;
use trail_recovery::{Recover, Recovery};
use trail_repository::Checked;
use trail_testkit::Fixture;
use trail_transport::{Error, fetch};

#[test]
fn a_failed_fetch_names_the_remote_and_retains_gits_diagnostic() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    let missing = f.root().join("absent.git");
    f.git(
        &local,
        &["remote", "add", "fork", missing.to_str().unwrap()],
    );

    let repo = checked(&local);
    let remote = remote(&repo, &"fork".parse().unwrap()).unwrap();
    let error = fetch(&remote, Durability::Off).unwrap_err();

    assert_eq!(
        error.to_string(),
        "Couldn't fetch Trail data from Git remote `fork`"
    );
    let Error::FetchFailed { source, .. } = error else {
        panic!("unexpected error: {error:?}");
    };
    assert_eq!(source.status.code(), Some(128));
    assert_eq!(source.to_string(), "Git exited with status 128");
    assert!(
        String::from_utf8_lossy(&source.stderr).contains("absent.git"),
        "{source:?}"
    );
}

#[test]
fn an_empty_remote_clears_stale_tracking_refs_without_needing_local_trail_data() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    f.bare_repo("remote");
    f.git(&local, &["remote", "add", "fork", "../remote"]);
    f.git(
        &local,
        &["update-ref", "refs/trail-remotes/fork/stale", "HEAD"],
    );
    let repo = checked(&local);
    let fork = remote(&repo, &"fork".parse().unwrap()).unwrap();

    fetch(&fork, Durability::Off).unwrap();

    assert!(git_stdout(&f, &local, &["for-each-ref", "refs/trail-remotes/fork/"]).is_empty());
}

#[test]
fn fetch_does_not_run_the_local_reference_transaction_hook() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    let upstream = f.bare_repo("remote");
    f.git(
        &local,
        &["push", upstream.to_str().unwrap(), "HEAD:refs/trail/config"],
    );
    f.git(&local, &["remote", "add", "fork", "../remote"]);
    install_hook(&local.join(".git/hooks"), "reference-transaction", "exit 1");
    let repo = checked(&local);
    let fork = remote(&repo, &"fork".parse().unwrap()).unwrap();

    fetch(&fork, Durability::Off).unwrap();

    assert!(!git_stdout(&f, &local, &["for-each-ref", "refs/trail-remotes/fork/"]).is_empty());
}

#[test]
fn fetch_updates_and_prunes_only_the_chosen_remotes_tracking_refs() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    let source = f.git_repo("source");
    let upstream = f.bare_repo("remote");
    f.git(&source, &["commit", "--allow-empty", "-m", "Publish"]);
    f.git(&source, &["tag", "published"]);
    f.git(
        &source,
        &[
            "push",
            upstream.to_str().unwrap(),
            "HEAD:refs/trail/config",
            "HEAD:refs/trail/tasks",
            "HEAD:refs/heads/code",
            "refs/tags/published",
        ],
    );
    f.git(&local, &["remote", "add", "fork", "../remote"]);
    f.git(
        &local,
        &[
            "config",
            "--add",
            "remote.fork.fetch",
            "+refs/trail/*:refs/remotes/fork/trail/*",
        ],
    );
    f.git(&local, &["config", "fetch.writeCommitGraph", "true"]);
    f.git(&local, &["config", "fetch.pruneTags", "true"]);
    f.git(&local, &["tag", "local-only"]);
    f.git(&local, &["update-ref", "refs/trail/config", "HEAD"]);
    f.git(
        &local,
        &["update-ref", "refs/trail-remotes/fork/stale", "HEAD"],
    );
    f.git(
        &local,
        &["update-ref", "refs/trail-remotes/fork-2/tasks", "HEAD"],
    );
    f.git(&local, &["pack-refs", "--all"]);
    let git_dir = local.join(".git");
    let fetch_head = git_dir.join("FETCH_HEAD");
    fs::write(&fetch_head, b"Existing FETCH_HEAD\n").unwrap();
    let before = outside_tracking(&f, &local);

    let repo = checked(&local);
    let remote = remote(&repo, &"fork".parse().unwrap()).unwrap();
    fetch(&remote, Durability::On).unwrap();

    assert_eq!(outside_tracking(&f, &local), before);
    assert_eq!(fs::read(&fetch_head).unwrap(), b"Existing FETCH_HEAD\n");
    assert!(!git_dir.join("objects/info/commit-graphs").exists());
    assert!(!git_dir.join("objects/info/commit-graph").exists());
    let tip = git_stdout(&f, &source, &["rev-parse", "HEAD"]);
    assert_eq!(
        git_stdout(&f, &local, &["for-each-ref", "refs/trail-remotes/fork/"]),
        format!(
            "{tip} commit\trefs/trail-remotes/fork/config\n{tip} commit\trefs/trail-remotes/fork/tasks"
        )
    );
}

fn install_hook(hooks: &Path, name: &str, body: &str) {
    use std::os::unix::fs::PermissionsExt;

    fs::create_dir_all(hooks).unwrap();
    let hook = hooks.join(name);
    fs::write(&hook, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(hook, fs::Permissions::from_mode(0o755)).unwrap();
}

fn permit(name: &RemoteName) -> PushPermit {
    let ConfigMatch::Empty(permit) = compare(name, Some([1; 20].into()), None, false).unwrap()
    else {
        panic!("an empty remote should permit a push");
    };
    permit
}

fn remote(repo: &Checked, name: &RemoteName) -> Result<ConfiguredRemote, trail_git_config::Error> {
    GitConfig::open(repo)?.remote(name)
}

fn checked(path: &Path) -> Checked {
    trail_repository::open(path).unwrap()
}

fn outside_tracking(f: &Fixture, repo: &Path) -> (Vec<String>, String) {
    let refs = git_stdout(
        f,
        repo,
        &["for-each-ref", "--format=%(refname) %(objectname)"],
    );
    let refs = refs
        .lines()
        .filter(|line| !line.starts_with("refs/trail-remotes/fork/"))
        .map(str::to_owned)
        .collect();
    (refs, git_stdout(f, repo, &["status", "--porcelain"]))
}

fn git_stdout(f: &Fixture, repo: &Path, args: &[&str]) -> String {
    String::from_utf8(f.git(repo, args).stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

#[test]
fn only_a_bug_pushes_to_a_remote_that_was_not_compared() {
    let [origin, fork] = ["origin", "fork"].map(|name| name.parse::<RemoteName>().unwrap());
    let mismatch = Error::PushPermitMismatch {
        remote: origin,
        compared: fork,
    };

    assert_eq!(mismatch.recovery(), Some(Recovery::Bug));
}
