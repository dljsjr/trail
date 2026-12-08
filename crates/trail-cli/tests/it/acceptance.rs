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
fn tasks_work_in_every_repository_kind() {
    assert_script_passes("repository-kinds");
}

#[test]
fn clones_and_forks_share_tasks() {
    assert_script_passes("sharing");
}

#[test]
fn bad_edits_and_newer_data_are_refused_and_only_sync_push_publishes() {
    assert_script_passes("edits-sync-and-format");
}

#[test]
fn daily_work_checks_relations_and_completion() {
    assert_script_passes("daily-work");
}

#[test]
fn synced_workflow_violations_stay_visible_until_repaired() {
    assert_script_passes("workflow-after-sync");
}

#[test]
fn cached_show_matches_git_and_stays_current() {
    assert_script_passes("show-cache");
}

#[test]
fn legacy_snapshot_import_preserves_old_keys_and_data() {
    assert_script_passes("import-legacy");
}

#[test]
fn task_markdown_is_explicit_and_keeps_unapplied_drafts() {
    assert_script_passes("explicit-markdown");
}

fn assert_script_passes(name: &str) {
    let fixture = Fixture::new();
    for tool in ["git", "jj", "jq"] {
        require_tool(&fixture, tool);
    }
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/acceptance/{name}.sh"));

    let output = fixture
        .command("sh", fixture.root())
        .arg(script)
        .env("TRAIL", env!("CARGO_BIN_EXE_trail"))
        .env_remove("LEGACY_TRAIL")
        .env_remove("SPRINT5_TRAIL")
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.ends_with(&format!("{name} acceptance: ok\n")),
        "{}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        stdout,
        String::from_utf8_lossy(&output.stderr)
    );
}
