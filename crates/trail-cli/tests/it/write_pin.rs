use std::fs;

use crate::{Run, Trail, compile_preload};

const DATA: &str = "refs/trail/data";

#[test]
fn a_write_cannot_publish_on_a_tip_that_its_rules_did_not_check() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let parent = trail.json(&["task", "create", "-p", "APP", "-t", "Parent"]);
    let key = parent["key"].as_str().unwrap();
    let id = parent["id"].as_str().unwrap();
    let base = trail.git(&["rev-parse", DATA]);
    trail.ok(&[
        "task", "create", "-p", "APP", "-t", "Child", "--parent", key,
    ]);
    let incoming = trail.git(&["rev-parse", DATA]);
    trail.git(&["update-ref", DATA, &base, &incoming]);

    // Staging reads the target's tail after selecting the board tip. Even if
    // that log stays unchanged, an outside ref move can invalidate the plan.
    let entry = trail.git(&["ls-tree", "-r", "--format=%(objectname)%x09%(path)", DATA]);
    let path_fragment = format!("/{id}/");
    let chunk = entry
        .lines()
        .find_map(|line| {
            let (object, path) = line.split_once('\t')?;
            path.contains(&path_fragment).then_some(object)
        })
        .unwrap();
    let (prefix, rest) = chunk.split_at(2);
    let object = format!("objects/{prefix}/{rest}");

    let scratch = trail.fixture.root();
    let prepared = scratch.join("incoming-ref");
    fs::write(&prepared, format!("{incoming}\n")).unwrap();
    let (preload, library) = compile_preload(
        &trail.fixture,
        scratch,
        include_str!("../fixtures/advance-ref-on-open.c"),
    );

    let mut write = trail
        .fixture
        .command(env!("CARGO_BIN_EXE_trail"), &trail.dir);
    write
        .args(["task", "complete", key, "--resolution", "WONTFIX"])
        .env(preload, library)
        .env("TRAIL_TEST_OBJECT", object)
        .env("TRAIL_TEST_NEXT_REF", &prepared)
        .env("TRAIL_TEST_LIVE_REF", trail.dir.join(".git").join(DATA));
    let result = Run::of(write);

    assert!(!prepared.exists(), "the test didn't advance the ref");
    assert_eq!(result.code, 1, "{}{}", result.stdout, result.stderr);
    assert_eq!(result.stdout, "");
    assert_eq!(
        result.stderr,
        concat!(
            "Error: Something else changed Git ref `refs/trail/data` while Trail was writing to it\n",
            "Hint: Run the command again.\n"
        )
    );
    assert_eq!(trail.git(&["rev-parse", DATA]), incoming);
}
