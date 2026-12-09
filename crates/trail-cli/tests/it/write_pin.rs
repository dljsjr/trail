use std::fs;

use crate::{Run, Trail};

const DATA: &str = "refs/trail/data";

#[test]
fn a_write_cannot_publish_on_a_tip_that_its_rules_did_not_check() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let parent = trail.json(&["task", "create", "-p", "APP", "-t", "Parent"]);
    let parent = parent["key"].as_str().unwrap();
    let unrelated = trail.json(&["task", "create", "-p", "APP", "-t", "Unrelated"]);
    let unrelated = unrelated["id"].as_str().unwrap();
    let base = trail.git(&["rev-parse", DATA]);
    trail.ok(&[
        "task", "create", "-p", "APP", "-t", "Child", "--parent", parent,
    ]);
    let incoming = trail.git(&["rev-parse", DATA]);
    trail.git(&["update-ref", DATA, &base, &incoming]);

    // The unrelated log is read after selecting the board tip, but its bytes
    // can be read unchanged even though the ref advances during that open.
    let entry = trail.git(&["ls-tree", "-r", "--format=%(objectname)%x09%(path)", DATA]);
    let path_fragment = format!("/{unrelated}/");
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
    let library = scratch.join("advance-ref.so");
    let source = scratch.join("advance-ref.c");
    fs::write(&source, include_str!("../fixtures/advance-ref-on-open.c")).unwrap();
    let (preload, flags): (_, &[_]) = if cfg!(target_os = "macos") {
        ("DYLD_INSERT_LIBRARIES", &["-dynamiclib"])
    } else {
        ("LD_PRELOAD", &["-shared", "-fPIC", "-ldl"])
    };
    let compile = trail
        .fixture
        .command("cc", scratch)
        .arg(&source)
        .args(flags)
        .arg("-o")
        .arg(&library)
        .output()
        .unwrap();
    assert!(
        compile.status.success(),
        "{}",
        String::from_utf8_lossy(&compile.stderr)
    );

    let mut write = trail
        .fixture
        .command(env!("CARGO_BIN_EXE_trail"), &trail.dir);
    write
        .args(["task", "complete", parent, "--resolution", "WONTFIX"])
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
