use std::fs;

use crate::{Run, Trail, compile_preload, sync::bare_remote};

#[test]
fn an_old_operation_index_is_neither_opened_nor_changed() {
    let local = Trail::default();
    let upstream = bare_remote(&local, "origin");
    let remote = Trail::default();
    remote.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    let observe = |trail: &Trail| {
        let file = trail.dir.join(".git/trail/opindex");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, b"old local index\n").unwrap();
        file
    };
    let old_local = observe(&local);
    let old_remote = observe(&remote);
    let scratch = tempfile::tempdir_in(local.fixture.root()).unwrap();
    let trace = scratch.path().join("reads");
    let (preload, library) = compile_preload(
        &local.fixture,
        scratch.path(),
        include_str!("../fixtures/count-object-opens.c"),
    );
    let run = |trail: &Trail, args: &[&str]| {
        fs::write(&trace, b"").unwrap();
        let mut command = trail
            .fixture
            .command(env!("CARGO_BIN_EXE_trail"), &trail.dir);
        command
            .args(args)
            .env(preload, &library)
            .env("TRAIL_TEST_OBJECT_READS", &trace);
        let run = Run::of(command);
        assert_eq!(run.code, 0, "{}", run.stderr);
        assert_eq!(run.stderr, "");
        let contents = fs::read_to_string(&trace).unwrap();
        assert!(
            !contents.lines().any(|line| line == "trail/opindex"),
            "{args:?} opened the old index"
        );
        for file in [&old_local, &old_remote] {
            assert_eq!(fs::read(file).unwrap(), b"old local index\n", "{args:?}");
        }
    };

    run(&local, &["init"]);
    run(&local, &["project", "create", "APP", "--name", "App"]);
    let task = local.json(&["task", "create", "-p", "APP", "-t", "First"]);
    let key = task["key"].as_str().unwrap();
    run(&local, &["sync", "--push"]);
    run(&remote, &["sync"]);
    run(&remote, &["task", "update", key, "--title", "Incoming"]);
    run(&remote, &["sync", "--push"]);
    run(&local, &["sync"]);
    run(&local, &["task", "update", key, "--title", "Ours"]);
    run(&remote, &["task", "update", key, "--title", "Theirs"]);
    run(&remote, &["sync", "--push"]);
    run(&local, &["sync"]);
    assert_eq!(
        local
            .git(&["rev-list", "--parents", "-n1", "refs/trail/data"])
            .split_whitespace()
            .count(),
        3
    );
}
