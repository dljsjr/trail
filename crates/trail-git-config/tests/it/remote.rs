use trail_git_config::{ConfiguredRemote, Error, GitConfig};
use trail_testkit::Fixture;

use crate::checked;
use trail_layout::RemoteName;
use trail_repository::Checked;

fn remote(repo: &Checked, name: &RemoteName) -> Result<ConfiguredRemote, Error> {
    GitConfig::open(repo)?.remote(name)
}

#[test]
fn a_mirror_fetch_refspec_must_not_write_a_local_store_ref_during_push() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    let upstream = f.bare_repo("upstream");
    f.git(
        &local,
        &["remote", "add", "fork", upstream.to_str().unwrap()],
    );
    f.git(&local, &["config", "remote.fork.fetch", "+refs/*:refs/*"]);
    let repo = checked(&local);
    let remote = remote(&repo, &"fork".parse().unwrap()).unwrap();

    let error = remote.check_push_tracking().unwrap_err();

    assert!(matches!(error, Error::PushTrackingRefspec { .. }));
    assert_eq!(
        error.to_string(),
        "Git setting `remote.fork.fetch` maps a pushed Trail ref outside `refs/trail-remotes/fork/`: `+refs/*:refs/*`"
    );
}

#[test]
fn only_fetch_refspecs_that_can_update_local_trail_refs_matter_to_push() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    let upstream = f.bare_repo("upstream");
    f.git(
        &local,
        &["remote", "add", "fork", upstream.to_str().unwrap()],
    );
    f.git(
        &local,
        &[
            "config",
            "--add",
            "remote.fork.fetch",
            "+refs/trail/*:refs/trail-remotes/fork/*",
        ],
    );
    f.git(
        &local,
        &["config", "--add", "remote.fork.fetch", "^refs/trail/future"],
    );
    let repo = checked(&local);
    let name = "fork".parse().unwrap();

    remote(&repo, &name).unwrap().check_push_tracking().unwrap();
}

#[test]
fn an_additional_literal_mapping_to_another_remotes_tracking_ref_is_unsafe() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    let upstream = f.bare_repo("upstream");
    f.git(
        &local,
        &["remote", "add", "fork", upstream.to_str().unwrap()],
    );
    f.git(
        &local,
        &[
            "config",
            "--add",
            "remote.fork.fetch",
            "+refs/trail/config:refs/trail-remotes/fork-2/config",
        ],
    );
    let repo = checked(&local);
    let name = "fork".parse().unwrap();

    let error = remote(&repo, &name)
        .unwrap()
        .check_push_tracking()
        .unwrap_err();

    assert!(matches!(error, Error::PushTrackingRefspec { .. }));
}

#[test]
fn a_malformed_fetch_refspec_names_its_setting_and_value() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    let upstream = f.bare_repo("upstream");
    f.git(
        &local,
        &["remote", "add", "fork", upstream.to_str().unwrap()],
    );
    let bad = "^refs/trail/*:refs/remotes/trail/*";
    f.git(&local, &["config", "remote.fork.fetch", bad]);
    let repo = checked(&local);

    let error = remote(&repo, &"fork".parse().unwrap()).unwrap_err();

    assert!(matches!(error, Error::FetchRefspec { .. }));
    assert_eq!(
        error.to_string(),
        format!("Git setting `remote.fork.fetch` has an invalid refspec: `{bad}`")
    );
}

#[test]
fn an_unconfigured_remote_is_refused_even_if_a_matching_path_exists() {
    let f = Fixture::new();
    let local = f.git_repo("local");
    f.bare_repo("local/fork");

    let error = remote(&checked(&local), &"fork".parse().unwrap()).unwrap_err();

    assert!(matches!(error, Error::UnconfiguredRemote(_)));
    assert_eq!(error.to_string(), "Git remote `fork` isn't configured");
}
