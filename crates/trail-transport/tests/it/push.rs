use trail_git_config::remote;
use trail_testkit::Fixture;
use trail_transport::{Error, PushRef, Rejection, push};

use crate::{checked, git_stdout, install_hook, permit};

#[test]
fn a_permit_for_another_remote_cannot_send_trail_data() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    let fork = f.bare_repo("fork");
    f.git(&local, &["remote", "add", "fork", "../fork"]);
    f.git(&local, &["update-ref", "refs/trail/config", "HEAD"]);
    let repo = checked(&local);
    let target = remote(&repo, &"fork".parse().unwrap()).unwrap();

    let error = push(&target, permit(&"origin".parse().unwrap())).unwrap_err();

    assert!(matches!(error, Error::PushPermitMismatch { .. }));
    assert_eq!(
        error.to_string(),
        "Can't push to Git remote `fork` after comparing Trail data with `origin`"
    );
    assert!(git_stdout(&f, &fork, &["for-each-ref"]).is_empty());
}

#[test]
fn a_push_that_never_reaches_the_remote_is_a_transport_error() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    f.git(&local, &["remote", "add", "fork", "../not-a-repo.git"]);
    f.git(&local, &["update-ref", "refs/trail/config", "HEAD"]);
    let repo = checked(&local);
    let fork = remote(&repo, &"fork".parse().unwrap()).unwrap();

    let error = push(&fork, permit(fork.name())).unwrap_err();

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
    f.git(&local, &["update-ref", "refs/trail/config", "HEAD"]);
    install_hook(
        &upstream.join("hooks"),
        "pre-receive",
        "echo 'Ask a maintainer before sharing' >&2; exit 1",
    );
    let repo = checked(&local);
    let fork = remote(&repo, &"fork".parse().unwrap()).unwrap();

    let report = push(&fork, permit(fork.name())).unwrap();

    assert_eq!(
        report.refs,
        [PushRef::Refused {
            name: b"refs/trail/config".to_vec(),
            kind: Rejection::Other,
            reason: "[remote rejected] (pre-receive hook declined)".to_owned(),
        }]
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
    f.git(&local, &["update-ref", "refs/trail/tasks", "HEAD"]);
    f.git(
        &other,
        &["commit", "--allow-empty", "-m", "A new remote commit"],
    );
    f.git(
        &other,
        &["push", upstream.to_str().unwrap(), "HEAD:refs/trail/tasks"],
    );
    let repo = checked(&local);
    let fork = remote(&repo, &"fork".parse().unwrap()).unwrap();

    let report = push(&fork, permit(fork.name())).unwrap();

    assert_eq!(
        report.refs,
        [PushRef::Refused {
            name: b"refs/trail/tasks".to_vec(),
            kind: Rejection::RemoteMoved,
            reason: "[rejected] (fetch first)".to_owned(),
        }]
    );
}

#[test]
fn a_push_reports_the_moved_ref_and_keeps_other_refs_that_were_accepted() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    let upstream = f.bare_repo("remote");
    f.git(&local, &["remote", "add", "fork", "../remote"]);
    f.git(&local, &["update-ref", "refs/trail/config", "HEAD"]);
    f.git(&local, &["update-ref", "refs/trail/tasks", "HEAD"]);
    f.git(&local, &["update-ref", "refs/trail/identities", "HEAD"]);
    f.git(
        &local,
        &["commit", "--allow-empty", "-m", "Advance the remote"],
    );
    f.git(
        &local,
        &["push", "fork", "refs/trail/config", "HEAD:refs/trail/tasks"],
    );
    let repo = checked(&local);
    let fork = remote(&repo, &"fork".parse().unwrap()).unwrap();

    let report = push(&fork, permit(fork.name())).unwrap();

    assert_eq!(
        report.refs,
        [
            PushRef::UpToDate(b"refs/trail/config".to_vec()),
            PushRef::Updated(b"refs/trail/identities".to_vec()),
            PushRef::Refused {
                name: b"refs/trail/tasks".to_vec(),
                kind: Rejection::RemoteMoved,
                reason: "[rejected] (non-fast-forward)".to_owned(),
            },
        ]
    );
    assert_eq!(
        git_stdout(&f, &upstream, &["rev-parse", "refs/trail/tasks"]),
        git_stdout(&f, &local, &["rev-parse", "HEAD"])
    );
    assert_eq!(
        git_stdout(&f, &upstream, &["rev-parse", "refs/trail/identities"]),
        git_stdout(&f, &local, &["rev-parse", "refs/trail/identities"])
    );
}

#[test]
fn already_shared_refs_are_reported_separately() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    let upstream = f.bare_repo("remote");
    f.git(&local, &["update-ref", "refs/trail/config", "HEAD"]);
    f.git(
        &local,
        &["push", upstream.to_str().unwrap(), "refs/trail/config"],
    );
    f.git(&local, &["remote", "add", "fork", "../remote"]);
    let repo = checked(&local);
    let fork = remote(&repo, &"fork".parse().unwrap()).unwrap();

    let report = push(&fork, permit(fork.name())).unwrap();

    assert_eq!(
        report.refs,
        [PushRef::UpToDate(b"refs/trail/config".to_vec())]
    );
}

#[test]
fn unsafe_tracking_configuration_stops_push_before_it_reaches_the_remote() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    let upstream = f.bare_repo("remote");
    f.git(&local, &["update-ref", "refs/trail/config", "HEAD"]);
    f.git(&local, &["remote", "add", "fork", "../remote"]);
    f.git(&local, &["config", "remote.fork.fetch", "+refs/*:refs/*"]);
    let repo = checked(&local);
    let fork = remote(&repo, &"fork".parse().unwrap()).unwrap();

    let error = push(&fork, permit(fork.name())).unwrap_err();

    assert!(matches!(error, Error::UnsafePushTracking(_)));
    assert!(git_stdout(&f, &upstream, &["for-each-ref"]).is_empty());
}

#[test]
fn a_remote_only_trail_ref_survives_push() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    let upstream = f.bare_repo("remote");
    f.git(&local, &["remote", "add", "fork", "../remote"]);
    f.git(&local, &["update-ref", "refs/trail/config", "HEAD"]);
    f.git(
        &local,
        &[
            "push",
            "fork",
            "refs/trail/config",
            "HEAD:refs/trail/projects",
        ],
    );
    let projects = git_stdout(&f, &upstream, &["rev-parse", "refs/trail/projects"]);
    let repo = checked(&local);
    let fork = remote(&repo, &"fork".parse().unwrap()).unwrap();

    push(&fork, permit(fork.name())).unwrap();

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
    f.git(&local, &["update-ref", "refs/trail/config", "HEAD"]);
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
    let fork = remote(&repo, &"fork".parse().unwrap()).unwrap();

    let report = push(&fork, permit(fork.name())).unwrap();

    assert_eq!(
        report.refs,
        [
            PushRef::Updated(b"refs/trail/config".to_vec()),
            PushRef::Updated(b"refs/trail/tasks".to_vec()),
        ]
    );
    assert_eq!(
        git_stdout(&f, &upstream, &["for-each-ref", "--format=%(refname)"]),
        "refs/trail/config\nrefs/trail/tasks"
    );
    assert_eq!(git_stdout(&f, &local, &["for-each-ref"]), before);
}
