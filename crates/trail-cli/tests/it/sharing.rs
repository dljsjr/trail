use std::{fs, path::Path};

use trail_testkit::Fixture;

use crate::{
    Trail,
    sync::{bare_remote, executable, new_task},
};

#[test]
fn git_jj_and_a_fork_converge_through_the_sync_command() {
    let git = Trail::initialized();
    let upstream = bare_remote(&git, "origin");
    let task = new_task(&git, "First");
    git.ok(&["sync", "--push"]);
    let colocated = clone_from(&upstream, Some("--colocate"));
    colocated.ok(&["sync", "--push"]);
    git.ok(&["task", "update", &task, "--priority", "HIGH"]);
    colocated.ok(&["task", "update", &task, "--desc", "Body from jj"]);
    git.ok(&["sync", "--push"]);
    colocated.ok(&["sync", "--push"]);
    git.ok(&["sync", "--push"]);
    let merged = git.json(&["task", "show", &task]);
    assert_eq!(merged["priority"], "HIGH");
    assert_eq!(merged["body"], "Body from jj");
    assert_eq!(
        colocated.json(&["task", "list"]),
        git.json(&["task", "list"])
    );

    let fork_path = git.fixture.root().join("fork.git");
    git.fixture.git(
        git.fixture.root(),
        &["clone", "--bare", upstream.to_str().unwrap(), "fork.git"],
    );
    let fork = clone_from(&fork_path, None);
    fork.git(&["remote", "add", "upstream", upstream.to_str().unwrap()]);
    fork.ok(&["sync", "upstream"]);
    fork.ok(&["task", "create", "-p", "APP", "-t", "From the fork"]);
    fork.ok(&["sync", "--push"]);

    colocated.git(&["remote", "add", "fork", fork_path.to_str().unwrap()]);
    colocated.ok(&["sync", "fork"]);
    colocated.ok(&["sync", "--push"]);
    git.ok(&["sync", "--push"]);
    let non_colocated = clone_from(&upstream, Some("--no-colocate"));
    non_colocated.ok(&["sync", "--push"]);

    let expected = fork.json(&["task", "list"]);
    assert_eq!(expected.as_array().unwrap().len(), 2);
    for clone in [&git, &colocated, &non_colocated] {
        assert_eq!(clone.json(&["task", "list"]), expected);
    }
}

fn clone_from(upstream: &Path, mode: Option<&str>) -> Trail {
    let fixture = Fixture::new();
    let url = upstream.to_str().unwrap();
    if let Some(mode) = mode {
        fixture.jj(fixture.root(), &["git", "clone", mode, url, "repo"]);
    } else {
        fixture.git(fixture.root(), &["clone", url, "repo"]);
    }
    let dir = fixture.root().join("repo");
    Trail { fixture, dir }
}

#[test]
fn fetch_and_push_both_run_outside_the_store_lock() {
    const PROBE: &str = "TRAIL_TEST_PROBE_SYNC_LOCK";
    if let Some(path) = std::env::var_os(PROBE) {
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .unwrap();
        file.try_lock()
            .expect("the Git transport must not hold the Trail lock");
        return;
    }
    let trail = Trail::initialized();
    bare_remote(&trail, "origin");
    let lock = trail.dir.join(".git/trail/lock");
    let binary = std::env::current_exe().unwrap();
    let calls = trail.fixture.root().join("git-calls");
    for (setting, program) in [
        ("uploadpack", "upload-pack"),
        ("receivepack", "receive-pack"),
    ] {
        let script = trail.fixture.root().join(setting);
        executable(
            &script,
            &format!(
                "{PROBE}='{}' '{}' --exact sharing::fetch_and_push_both_run_outside_the_store_lock >&2\nprintf '%s\\n' '{program}' >> '{}'\nexec git {program} \"$@\"",
                lock.display(),
                binary.display(),
                calls.display(),
            ),
        );
        trail.git(&[
            "config",
            &format!("remote.origin.{setting}"),
            script.to_str().unwrap(),
        ]);
    }

    trail.ok(&["sync", "--push"]);

    assert_eq!(
        fs::read_to_string(calls).unwrap(),
        "upload-pack\nreceive-pack\n"
    );
}
