use std::{
    fs::{self, Permissions},
    io::Write,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::Command,
};

use crate::{Run, Trail};

#[test]
fn show_prints_exact_markdown_for_a_task_id_without_a_working_tree() {
    let mut trail = Trail::default();
    trail.dir = trail.fixture.bare_repo("bare.git");
    trail.ok(&["init"]);
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let body = "# Notes\n\nCafé\n";
    let task = trail.json(&["task", "create", "-p", "APP", "-t", "First", "--desc", body]);

    let markdown = trail.ok(&["md", "show", task["id"].as_str().unwrap()]);

    // The checked task-create result supplies the timestamps; the rest is the task document.
    assert_eq!(
        markdown,
        format!(
            "---\ntitle: First\nproject: APP\nkind: TASK\nassignee: UNASSIGNED\npriority: MEDIUM\nreporter: Test User\nstatus: NOT STARTED\ncreated_at: {}\nupdated_at: {}\n---\n\n{body}\n",
            task["created_at"].as_str().unwrap(),
            task["updated_at"].as_str().unwrap()
        )
    );
}

#[test]
fn show_rejects_json_as_an_argument_error() {
    let trail = Trail::default();
    let run = trail.run(&["md", "show", "APP-1", "--format", "json"]);

    assert_eq!(run.code, 2, "{}", run.stderr);
    assert!(run.stdout.is_empty());
    assert!(
        run.stderr.contains("must be 'text' for Markdown commands"),
        "{}",
        run.stderr
    );
}

fn make_executable(trail: &Trail, script: &str) -> PathBuf {
    let mut executable = tempfile::Builder::new()
        .prefix("editor script ")
        .tempfile_in(trail.fixture.root())
        .unwrap();
    writeln!(executable, "#!/bin/sh\nset -eu\n{script}").unwrap();
    fs::set_permissions(executable.path(), Permissions::from_mode(0o700)).unwrap();
    let (_, executable) = executable.keep().unwrap();
    executable
}

pub(crate) fn editor(trail: &Trail, task: &str, script: &str) -> Command {
    let mut command = edit_command(trail, task);
    command.arg("--editor").arg(make_executable(trail, script));
    command
}

fn edit_command(trail: &Trail, task: &str) -> Command {
    let temporary = trail.fixture.root().join("draft area");
    fs::create_dir_all(&temporary).unwrap();
    let mut command = trail
        .fixture
        .command(env!("CARGO_BIN_EXE_trail"), &trail.dir);
    command
        .args(["md", "edit", task])
        .env("TMPDIR", temporary)
        .env("TRAIL_BIN", env!("CARGO_BIN_EXE_trail"))
        .env("TRAIL_TEST_REPO", &trail.dir)
        .env("TRAIL_TEST_TASK", task)
        .env_remove("VISUAL")
        .env_remove("EDITOR");
    command
}

#[test]
fn editing_the_body_keeps_a_priority_written_while_the_editor_is_open() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let task = trail.json(&["task", "create", "-p", "APP", "-t", "First"]);
    let key = task["key"].as_str().unwrap();
    let shown = trail.ok(&["md", "show", key]);
    let initial = trail.fixture.root().join("shown.md");
    fs::write(&initial, shown.as_bytes()).unwrap();

    let mut command = editor(
        &trail,
        key,
        r#"
        cmp "$INITIAL" "$1"
        "$TRAIL_BIN" task update "$TRAIL_TEST_TASK" --priority HIGH >/dev/null &
        writer=$!
        (sleep 10; kill "$writer" 2>/dev/null || :) >/dev/null 2>&1 &
        watchdog=$!
        wait "$writer"
        kill "$watchdog" 2>/dev/null || :
        printf '\nAn edited body.\n' >> "$1"
        "#,
    );
    command.env("INITIAL", initial);
    let run = Run::of(command);

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.is_empty());
    let changed = trail.json(&["task", "show", key]);
    assert_eq!(changed["priority"], "HIGH");
    assert_eq!(changed["body"], "An edited body.");
    let history = trail.json(&["task", "history", key]);
    assert_eq!(history.as_array().unwrap().len(), 3);
    assert_eq!(history[2]["source"], "manual_edit");
}

#[test]
fn visual_supplies_a_quoted_executable_and_arguments_in_a_bare_repository() {
    let mut trail = Trail::default();
    trail.dir = trail.fixture.bare_repo("bare.git");
    trail.ok(&["init"]);
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let task = trail.json(&["task", "create", "-p", "APP", "-t", "First"]);
    let key = task["key"].as_str().unwrap();
    let program = make_executable(
        &trail,
        r#"
        test "$1" = 'one word pair'
        sed 's/title: First/title: Edited/' "$2" > "$2.new"
        mv "$2.new" "$2"
        "#,
    );
    let mut command = edit_command(&trail, key);
    command
        .env("VISUAL", format!("'{}' 'one word pair'", program.display()))
        .env("EDITOR", "false");

    let run = Run::of(command);

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.is_empty());
    assert_eq!(trail.json(&["task", "show", key])["title"], "Edited");
}
