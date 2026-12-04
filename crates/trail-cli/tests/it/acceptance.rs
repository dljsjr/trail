use std::path::Path;

use trail_testkit::Fixture;

fn require_tool(fixture: &Fixture, tool: &str) {
    let found = fixture
        .command(tool, fixture.root())
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success());
    assert!(
        found,
        "the acceptance script needs `{tool}` on PATH, and `{tool} --version` failed"
    );
}

#[test]
fn sprint_01_script_passes_in_every_repository_kind() {
    assert_script_passes(1);
}

#[test]
fn sprint_02_script_passes_between_clones() {
    assert_script_passes(2);
}

#[test]
#[ignore = "red until sprint 3 is built; run with `--run-ignored only`"]
fn sprint_03_script_passes() {
    assert_script_passes(3);
}

fn assert_script_passes(sprint: u8) {
    let fixture = Fixture::new();
    for tool in ["git", "jj", "jq"] {
        require_tool(&fixture, tool);
    }
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("tests/acceptance/sprint-{sprint:02}.sh"));

    let output = fixture
        .command("sh", fixture.root())
        .arg(script)
        .env("TRAIL", env!("CARGO_BIN_EXE_trail"))
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.ends_with(&format!("sprint {sprint} acceptance: ok\n")),
        "{}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        stdout,
        String::from_utf8_lossy(&output.stderr)
    );
}
