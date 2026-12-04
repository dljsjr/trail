// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(clippy::unwrap_used)]

use trail_testkit::Fixture;

#[test]
fn prints_each_measurement_of_a_small_history() {
    let fixture = Fixture::new();
    let repository = fixture.root().join("repository");

    let output = fixture
        .command(env!("CARGO_BIN_EXE_trail-bench-opindex"), fixture.root())
        .args([repository.to_str().unwrap(), "3", "4", "5"])
        .output()
        .unwrap();

    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let measured: Vec<_> = stdout
        .lines()
        .map(|line| line.split(':').next().unwrap())
        .collect();
    assert_eq!(
        measured,
        [
            "commits",
            "build from the refs",
            "load",
            "index file",
            "walk of new writes to the busy task",
            "recording one write",
            "causality",
        ],
        "{stdout}"
    );
}
