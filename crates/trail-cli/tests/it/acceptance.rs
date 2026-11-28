use std::path::Path;
use std::process::Command;

use trail_testkit::Fixture;

fn require_tool(tool: &str) {
    let found = Command::new(tool)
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
    for tool in ["git", "jj", "jq"] {
        require_tool(tool);
    }
    let fixture = Fixture::new();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/acceptance/sprint-01.sh");

    let output = fixture
        .command("sh", fixture.root())
        .arg(script)
        .env("TRAIL", env!("CARGO_BIN_EXE_trail"))
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
