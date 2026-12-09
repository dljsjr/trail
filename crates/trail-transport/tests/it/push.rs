use trail_testkit::Fixture;
use trail_transport::{Error, PushStatus, Rejection};

use crate::{checked, git_stdout, install_hook, push_to};

#[test]
fn a_push_that_never_reaches_the_remote_is_a_transport_error() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    f.git(&local, &["remote", "add", "fork", "../not-a-repo.git"]);
    f.git(&local, &["update-ref", "refs/trail/data", "HEAD"]);
    let repo = checked(&local);

    let error = push_to(&repo, "fork").unwrap_err();

    assert_eq!(
        error.to_string(),
        "Couldn't push Trail data to Git remote `fork`"
    );
    let Error::PushFailed { source, .. } = error else {
        panic!("unexpected error: {error:?}");
    };
    assert!(!source.status.success());
    assert!(String::from_utf8_lossy(&source.stderr).contains("not-a-repo.git"));
}

#[test]
fn a_remote_hook_refusal_is_not_reported_as_a_moved_remote() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    let upstream = f.bare_repo("remote");
    f.git(&local, &["remote", "add", "fork", "../remote"]);
    f.git(&local, &["update-ref", "refs/trail/data", "HEAD"]);
    install_hook(
        &upstream.join("hooks"),
        "pre-receive",
        "echo 'Ask a maintainer before sharing' >&2; exit 1",
    );
    let repo = checked(&local);

    let report = push_to(&repo, "fork").unwrap();

    assert_eq!(
        report.status,
        PushStatus::Refused {
            kind: Rejection::Other,
            reason: "[remote rejected] (pre-receive hook declined)".to_owned(),
            destination: None,
        }
    );
    assert!(
        String::from_utf8_lossy(&report.stderr).contains("remote: Ask a maintainer before sharing")
    );
    assert!(git_stdout(&f, &upstream, &["for-each-ref"]).is_empty());
}

#[test]
fn an_unknown_remote_tip_is_also_reported_as_a_moved_remote() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    let other = f.git_repo("other");
    let upstream = f.bare_repo("remote");
    f.git(&local, &["remote", "add", "fork", "../remote"]);
    f.git(&local, &["update-ref", "refs/trail/data", "HEAD"]);
    f.git(
        &other,
        &["commit", "--allow-empty", "-m", "A new remote commit"],
    );
    f.git(
        &other,
        &["push", upstream.to_str().unwrap(), "HEAD:refs/trail/data"],
    );
    let repo = checked(&local);

    let report = push_to(&repo, "fork").unwrap();

    assert_eq!(
        report.status,
        PushStatus::Refused {
            kind: Rejection::RemoteMoved,
            reason: "[rejected] (fetch first)".to_owned(),
            destination: None,
        }
    );
}

#[test]
fn already_shared_refs_are_reported_separately() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    let upstream = f.bare_repo("remote");
    f.git(&local, &["update-ref", "refs/trail/data", "HEAD"]);
    f.git(
        &local,
        &["push", upstream.to_str().unwrap(), "refs/trail/data"],
    );
    f.git(&local, &["remote", "add", "fork", "../remote"]);
    let repo = checked(&local);

    let report = push_to(&repo, "fork").unwrap();

    assert_eq!(report.status, PushStatus::UpToDate);
}

#[test]
fn an_updated_url_counts_even_if_the_next_url_is_up_to_date() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    let upstream = f.bare_repo("remote");
    f.bare_repo("mirror");
    f.git(&local, &["update-ref", "refs/trail/data", "HEAD"]);
    f.git(&local, &["push", "../mirror", "refs/trail/data"]);
    f.git(&local, &["remote", "add", "fork", "../remote"]);
    for url in ["../remote", "../mirror"] {
        f.git(
            &local,
            &["remote", "set-url", "--add", "--push", "fork", url],
        );
    }

    let report = push_to(&checked(&local), "fork").unwrap();

    assert_eq!(report.status, PushStatus::Updated);
    let new = git_stdout(&f, &local, &["rev-parse", "refs/trail/data"]);
    assert_eq!(
        git_stdout(&f, &upstream, &["rev-parse", "refs/trail/data"]),
        new
    );
}

#[test]
fn an_unreachable_url_is_a_transport_error_even_after_another_url_updated() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    let upstream = f.bare_repo("remote");
    f.git(&local, &["update-ref", "refs/trail/data", "HEAD"]);
    f.git(&local, &["remote", "add", "fork", "../remote"]);
    for url in ["../remote", "../not-a-repo.git"] {
        f.git(
            &local,
            &["remote", "set-url", "--add", "--push", "fork", url],
        );
    }

    let error = push_to(&checked(&local), "fork").unwrap_err();

    let Error::PushFailed { source, .. } = error else {
        panic!("unexpected error: {error:?}");
    };
    assert!(String::from_utf8_lossy(&source.stderr).contains("not-a-repo.git"));
    let new = git_stdout(&f, &local, &["rev-parse", "refs/trail/data"]);
    assert_eq!(
        git_stdout(&f, &upstream, &["rev-parse", "refs/trail/data"]),
        new
    );
}

#[test]
fn a_fatal_connection_error_is_not_hidden_by_an_earlier_refusal() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    let upstream = f.bare_repo("remote");
    install_hook(&upstream.join("hooks"), "pre-receive", "exit 1");
    f.git(&local, &["update-ref", "refs/trail/data", "HEAD"]);
    f.git(&local, &["remote", "add", "fork", "../remote"]);
    for url in ["../remote", "../not-a-repo.git"] {
        f.git(
            &local,
            &["remote", "set-url", "--add", "--push", "fork", url],
        );
    }

    let error = push_to(&checked(&local), "fork").unwrap_err();

    let Error::PushFailed { source, .. } = error else {
        panic!("unexpected error: {error:?}");
    };
    assert!(String::from_utf8_lossy(&source.stderr).contains("not-a-repo.git"));
}

#[test]
fn unsafe_tracking_configuration_stops_push_before_it_reaches_the_remote() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    let upstream = f.bare_repo("remote");
    f.git(&local, &["update-ref", "refs/trail/data", "HEAD"]);
    f.git(&local, &["remote", "add", "fork", "../remote"]);
    f.git(&local, &["config", "remote.fork.fetch", "+refs/*:refs/*"]);
    let repo = checked(&local);

    let error = push_to(&repo, "fork").unwrap_err();

    assert!(matches!(error, Error::UnsafePushTracking(_)));
    assert!(git_stdout(&f, &upstream, &["for-each-ref"]).is_empty());
}

#[test]
fn a_remote_only_trail_ref_survives_push() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    let upstream = f.bare_repo("remote");
    f.git(&local, &["remote", "add", "fork", "../remote"]);
    f.git(&local, &["update-ref", "refs/trail/data", "HEAD"]);
    f.git(
        &local,
        &[
            "push",
            "fork",
            "refs/trail/data",
            "HEAD:refs/trail/projects",
        ],
    );
    let projects = git_stdout(&f, &upstream, &["rev-parse", "refs/trail/projects"]);
    let repo = checked(&local);

    push_to(&repo, "fork").unwrap();

    assert_eq!(
        git_stdout(&f, &upstream, &["rev-parse", "refs/trail/projects"]),
        projects
    );
}

#[test]
fn push_publishes_all_trail_refs_to_an_empty_remote_without_sending_code() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    let upstream = f.bare_repo("remote");
    f.git(&local, &["remote", "add", "fork", "../remote"]);
    f.git(&local, &["update-ref", "refs/trail/data", "HEAD"]);
    f.git(&local, &["update-ref", "refs/trail/tasks", "HEAD"]);
    f.git(&local, &["tag", "-am", "Code release", "code-v1"]);
    for (key, value) in [
        ("remote.fork.mirror", "true"),
        ("push.followTags", "true"),
        ("push.pushOption", "unwanted"),
        ("push.gpgSign", "true"),
        ("push.recurseSubmodules", "on-demand"),
    ] {
        f.git(&local, &["config", key, value]);
    }
    install_hook(&local.join(".git/hooks"), "pre-push", "exit 1");
    let before = git_stdout(&f, &local, &["for-each-ref"]);
    let repo = checked(&local);

    let report = push_to(&repo, "fork").unwrap();

    assert_eq!(report.status, PushStatus::Updated);
    assert_eq!(
        git_stdout(&f, &upstream, &["for-each-ref", "--format=%(refname)"]),
        "refs/trail/data"
    );
    assert_eq!(git_stdout(&f, &local, &["for-each-ref"]), before);
}
