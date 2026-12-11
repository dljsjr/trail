use std::{
    fs::{self, Permissions},
    io::Write,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::Command,
    sync::mpsc,
    time::Duration,
};

use crate::{Run, Trail};

fn task_board() -> (Trail, String) {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let task = trail.json(&["task", "create", "-p", "APP", "-t", "First"]);
    (trail, task["key"].as_str().unwrap().to_owned())
}

fn data_tip(trail: &Trail) -> String {
    trail.git(&["rev-parse", "refs/trail/data"])
}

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
fn markdown_commands_reject_json_as_an_argument_error() {
    let trail = Trail::default();
    for command in ["show", "edit"] {
        let run = trail.run(&["md", command, "APP-1", "--format", "json"]);

        assert_eq!(run.code, 2, "{}", run.stderr);
        assert!(run.stdout.is_empty());
        assert!(
            run.stderr.contains("must be 'text' for Markdown commands"),
            "{}",
            run.stderr
        );
    }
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
    let temporary = temporary_path(trail);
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

fn temporary_path(trail: &Trail) -> PathBuf {
    trail.fixture.root().join("draft area")
}

const NESTED_WRITE: &str = r#"
    write_task() {
        "$TRAIL_BIN" task "$@" >/dev/null &
        writer=$!
        tries=0
        while kill -0 "$writer" 2>/dev/null; do
            if [ "$tries" -eq 200 ]; then
                kill "$writer" 2>/dev/null || :
                break
            fi
            tries=$((tries + 1))
            sleep 0.05
        done
        wait "$writer"
    }
"#;

#[test]
fn editing_the_body_keeps_a_priority_written_while_the_editor_is_open() {
    let (trail, key) = task_board();
    let key = key.as_str();
    let shown = trail.ok(&["md", "show", key]);
    let initial = trail.fixture.root().join("shown.md");
    fs::write(&initial, shown.as_bytes()).unwrap();

    let mut command = editor(
        &trail,
        key,
        &format!(
            r#"{NESTED_WRITE}
        cmp "$INITIAL" "$1"
        write_task update "$TRAIL_TEST_TASK" --priority HIGH
        printf '\nAn edited body.\n' >> "$1"
        "#
        ),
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
fn a_typed_key_that_became_ambiguous_refuses_and_keeps_the_draft() {
    let (trail, key) = task_board();
    let peers = ["First peer", "Second peer"].map(|title| {
        trail.json(&["task", "create", "-p", "APP", "-t", title])["key"]
            .as_str()
            .unwrap()
            .to_owned()
    });
    let give_alias = |peer: &str| {
        let document = trail.ok(&["md", "show", peer]);
        let edited = document.replacen("---\n", "---\nlegacy_keys: [OLD-1]\n", 1);
        let run = crate::task_files::edit_to(&trail, peer, &edited);
        assert_eq!(run.code, 0, "{}", run.stderr);
    };
    give_alias(&peers[0]);
    let start = data_tip(&trail);
    give_alias(&peers[1]);
    let ambiguous = data_tip(&trail);
    trail.git(&["update-ref", "refs/trail/data", &start]);
    let original = trail.ok(&["md", "show", &key]);
    let edited = original.replacen("---\n", "---\nrelated: [OLD-1]\n", 1);
    let replacement = trail.fixture.root().join("edited.md");
    fs::write(&replacement, &edited).unwrap();
    let mut command = editor(
        &trail,
        &key,
        r#"
        git update-ref refs/trail/data "$AMBIGUOUS"
        cat "$REPLACEMENT" >"$1"
        "#,
    );
    command
        .env("AMBIGUOUS", &ambiguous)
        .env("REPLACEMENT", replacement);

    let run = Run::of(command);

    assert_eq!(run.code, 1, "{}", run.stderr);
    assert_eq!(run.stdout, "");
    let saved = crate::task_files::saved_draft(&run);
    assert_eq!(
        run.stderr,
        format!(
            "Error: Couldn't finish editing task `{key}`\nCaused by: More than one task matches `OLD-1`\nHint: Find the draft at {}.\n",
            saved.display()
        )
    );
    assert_eq!(fs::read_to_string(saved).unwrap(), edited);
    assert_eq!(data_tip(&trail), ambiguous);
}

#[test]
fn a_reference_made_stale_while_editing_refuses_and_keeps_the_draft() {
    let (trail, key) = task_board();
    let rewind = data_tip(&trail);
    let peer = trail.json(&["task", "create", "-p", "APP", "-t", "Peer"]);
    let peer = peer["key"].as_str().unwrap();
    let location = trail.fixture.root().join("opened draft path");
    let mut command = editor(
        &trail,
        &key,
        r#"
        printf '%s' "$1" >"$DRAFT_LOCATION"
        awk -v peer="$PEER" '/^---$/ && NR > 1 && !done { print "related:"; print "  - " peer; done = 1 } { print }' "$1" >"$1.new"
        mv "$1.new" "$1"
        git update-ref refs/trail/data "$REWIND"
    "#,
    );
    command
        .env("DRAFT_LOCATION", &location)
        .env("PEER", peer)
        .env("REWIND", &rewind);

    let run = Run::of(command);
    let draft_path = fs::read_to_string(location).unwrap();
    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(run.stdout.is_empty());
    assert_eq!(
        run.stderr,
        format!(
            "Error: Couldn't finish editing task `{key}`\nCaused by: No task matches `{peer}`\nHint: Find the draft at {draft_path}.\n"
        )
    );
    assert!(
        fs::read_to_string(draft_path)
            .unwrap()
            .contains(&format!("related:\n  - {peer}\n"))
    );
    assert_eq!(data_tip(&trail), rewind);
}

#[test]
fn a_typed_identity_that_became_ambiguous_lists_candidates_and_keeps_the_draft() {
    let (trail, key) = task_board();
    let author = trail.git(&["config", "trail.identity"]);
    trail.git(&["config", "user.name", "Duplicate Author"]);
    let create_author = |email: &str| {
        trail.git(&["config", "user.email", email]);
        trail.git(&["config", "--unset", "trail.identity"]);
        trail.json(&["task", "create", "-p", "APP", "-t", email])["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let first = create_author("first@example.com");
    let start = data_tip(&trail);
    let second = create_author("second@example.com");
    let ambiguous = data_tip(&trail);
    let mut identities =
        [first, second].map(|task| trail.json(&["task", "show", &task])["reporter"].clone());
    identities.sort_by_key(|value| {
        value["id"]
            .as_str()
            .unwrap()
            .parse::<trail_id::EntityId>()
            .unwrap()
    });
    trail.git(&["config", "trail.identity", &author]);
    trail.git(&["update-ref", "refs/trail/data", &start]);
    let edited = trail
        .ok(&["md", "show", &key])
        .replace("assignee: UNASSIGNED", "assignee: Duplicate Author");
    let replacement = trail.fixture.root().join("edited.md");
    fs::write(&replacement, &edited).unwrap();
    let mut command = editor(
        &trail,
        &key,
        r#"
        git update-ref refs/trail/data "$AMBIGUOUS"
        cat "$REPLACEMENT" >"$1"
        "#,
    );
    command
        .env("AMBIGUOUS", &ambiguous)
        .env("REPLACEMENT", replacement);

    let run = Run::of(command);

    assert_eq!(run.code, 1, "{}", run.stderr);
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr
            .contains("Caused by: More than one identity matches `Duplicate Author`\n"),
        "{}",
        run.stderr
    );
    let [first, second] = identities.map(|value| value["name"].as_str().unwrap().to_owned());
    assert!(
        run.stderr.contains(&format!(
            "Hint: Use one of these identity labels:\n  {first}\n  {second}\n"
        )),
        "{}",
        run.stderr
    );
    assert_eq!(
        fs::read_to_string(crate::task_files::saved_draft(&run)).unwrap(),
        edited
    );
    assert_eq!(data_tip(&trail), ambiguous);
}

#[test]
fn a_typed_identity_can_be_added_while_the_editor_is_open() {
    let (trail, key) = task_board();
    let start = data_tip(&trail);
    let author = trail.git(&["config", "trail.identity"]);
    trail.git(&["config", "user.name", "Late Author"]);
    trail.git(&["config", "user.email", "late@example.com"]);
    trail.git(&["config", "--unset", "trail.identity"]);
    trail.ok(&["task", "create", "-p", "APP", "-t", "Another task"]);
    let late_author = trail.git(&["config", "trail.identity"]);
    let later_tip = data_tip(&trail);
    trail.git(&["config", "trail.identity", &author]);
    trail.git(&["update-ref", "refs/trail/data", &start]);
    let mut command = editor(
        &trail,
        &key,
        r#"
        git update-ref refs/trail/data "$LATER_TIP"
        sed 's/^assignee: UNASSIGNED$/assignee: Late Author/' "$1" >"$1.new"
        mv "$1.new" "$1"
        "#,
    );
    command.env("LATER_TIP", later_tip);

    let run = Run::of(command);

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(run.stdout, "");
    assert_eq!(run.stderr, "");
    let shown = trail.json(&["task", "show", &key]);
    assert_eq!(shown["assignee"]["id"], late_author);
}

#[test]
fn an_identity_made_stale_while_editing_has_an_identity_refusal() {
    let (trail, key) = task_board();
    let rewind = data_tip(&trail);
    let author = trail.git(&["config", "trail.identity"]);
    trail.git(&["config", "user.name", "Late Author"]);
    trail.git(&["config", "user.email", "late@example.com"]);
    trail.git(&["config", "--unset", "trail.identity"]);
    trail.ok(&["task", "update", &key, "--title", "New title"]);
    trail.git(&["config", "trail.identity", &author]);
    let location = trail.fixture.root().join("opened draft path");
    let mut command = editor(
        &trail,
        &key,
        r#"
        printf '%s' "$1" >"$DRAFT_LOCATION"
        sed 's/^assignee: UNASSIGNED$/assignee: Late Author/' "$1" >"$1.new"
        mv "$1.new" "$1"
        git update-ref refs/trail/data "$REWIND"
    "#,
    );
    command
        .env("DRAFT_LOCATION", &location)
        .env("REWIND", &rewind);

    let run = Run::of(command);
    let draft_path = fs::read_to_string(location).unwrap();
    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(run.stdout.is_empty());
    assert_eq!(
        run.stderr,
        format!(
            "Error: Couldn't finish editing task `{key}`\nCaused by: No identity matches `Late Author`\nHint: Find the draft at {draft_path}.\n"
        )
    );
    assert!(
        fs::read_to_string(draft_path)
            .unwrap()
            .contains("assignee: Late Author\n")
    );
    assert_eq!(data_tip(&trail), rewind);
}

#[test]
fn an_editor_that_removes_the_draft_leaves_only_its_attempted_read_path() {
    let (trail, key) = task_board();
    let location = trail.fixture.root().join("opened draft path");
    let mut command = editor(
        &trail,
        &key,
        "printf '%s' \"$1\" >\"$DRAFT_LOCATION\"\nrm \"$1\"",
    );
    command.env("DRAFT_LOCATION", &location);

    let run = Run::of(command);
    let draft_path = fs::read_to_string(location).unwrap();
    let io = fs::read(&draft_path).unwrap_err();
    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(run.stdout.is_empty());
    assert_eq!(
        run.stderr,
        format!(
            "Error: Couldn't finish editing task `{key}`\nCaused by:\n1: Couldn't read the Markdown draft: {draft_path}\n2: {io}\n"
        )
    );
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

#[test]
fn a_failed_editor_leaves_a_private_draft_and_no_stdout_or_commit() {
    let (trail, key) = task_board();
    let tip = data_tip(&trail);
    let record = trail.fixture.root().join("path");
    let mut command = editor(
        &trail,
        &key,
        r#"
        printf '%s' "$1" > "$RECORD"
        printf 'Edited but failed\n' > "$1"
        printf 'Output from editor\n'
        exit 17
        "#,
    );
    command.env("RECORD", &record);

    let run = Run::of(command);

    assert_eq!(run.code, 1);
    assert!(run.stdout.is_empty());
    assert!(
        run.stderr.contains("Output from editor\n"),
        "{}",
        run.stderr
    );
    assert!(run.stderr.contains("exit status: 17"), "{}", run.stderr);
    let saved = PathBuf::from(fs::read_to_string(record).unwrap());
    assert!(
        run.stderr.contains(saved.to_str().unwrap()),
        "{}",
        run.stderr
    );
    assert_eq!(fs::read_to_string(&saved).unwrap(), "Edited but failed\n");
    assert_eq!(saved.metadata().unwrap().permissions().mode() & 0o077, 0);
    assert_eq!(
        saved
            .parent()
            .unwrap()
            .metadata()
            .unwrap()
            .permissions()
            .mode()
            & 0o077,
        0
    );
    assert_eq!(data_tip(&trail), tip);
}

#[test]
fn an_unstartable_editor_leaves_the_original_draft() {
    let (trail, key) = task_board();
    let tip = data_tip(&trail);
    let original = trail.ok(&["md", "show", &key]);
    let mut command = edit_command(&trail, &key);
    command
        .arg("--editor")
        .arg(trail.fixture.root().join("missing editor"));

    let run = Run::of(command);

    assert_eq!(run.code, 1);
    assert!(run.stdout.is_empty());
    assert!(
        run.stderr.contains("Couldn't start the editor"),
        "{}",
        run.stderr
    );
    let [directory] = fs::read_dir(temporary_path(&trail))
        .unwrap()
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    let saved = directory.unwrap().path().join("task.md");
    assert!(
        run.stderr.contains(saved.to_str().unwrap()),
        "{}",
        run.stderr
    );
    assert_eq!(fs::read_to_string(saved).unwrap(), original);
    assert_eq!(data_tip(&trail), tip);
}

#[test]
fn a_refused_field_keeps_the_edited_bytes_without_a_commit() {
    let (trail, key) = task_board();
    let tip = data_tip(&trail);
    let record = trail.fixture.root().join("path");
    let mut command = editor(
        &trail,
        &key,
        r#"
        printf '%s' "$1" > "$RECORD"
        sed 's/^priority: MEDIUM$/priority: ~/' "$1" > "$1.new"
        mv "$1.new" "$1"
        "#,
    );
    command.env("RECORD", &record);

    let run = Run::of(command);

    assert_eq!(run.code, 1);
    assert!(run.stdout.is_empty());
    assert!(run.stderr.contains("has no value"), "{}", run.stderr);
    assert!(
        run.stderr.contains("If you meant that text, quote it"),
        "{}",
        run.stderr
    );
    let path = fs::read_to_string(record).unwrap();
    assert!(run.stderr.contains(&path), "{}", run.stderr);
    let original = trail.ok(&["md", "show", &key]);
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        original.replace("priority: MEDIUM", "priority: ~")
    );
    assert_eq!(data_tip(&trail), tip);
}

#[test]
fn completion_is_checked_against_a_blocker_reopened_after_the_editor_opens() {
    let (trail, key) = task_board();
    let blocker = trail.json(&["task", "create", "-p", "APP", "-t", "Blocker"]);
    let blocker = blocker["key"].as_str().unwrap();
    trail.ok(&["task", "complete", blocker, "--resolution", "DONE"]);
    trail.ok(&["task", "update", &key, "--blocked-by", blocker]);
    let record = trail.fixture.root().join("path");
    let mut command = editor(
        &trail,
        &key,
        &format!(
            r#"{NESTED_WRITE}
        printf '%s' "$1" > "$RECORD"
        write_task reopen "$BLOCKER"
        awk '/^status: NOT STARTED$/ {{ print "status: COMPLETE"; print "resolution: DONE"; next }} {{ print }}' "$1" > "$1.new"
        mv "$1.new" "$1"
        "#
        ),
    );
    command.env("BLOCKER", blocker).env("RECORD", &record);

    let run = Run::of(command);

    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(
        run.stderr
            .contains(&format!("has an open blocker, `{blocker}`")),
        "{}",
        run.stderr
    );
    let path = fs::read_to_string(record).unwrap();
    assert!(run.stderr.contains(&path), "{}", run.stderr);
    assert!(
        fs::read_to_string(path)
            .unwrap()
            .contains("status: COMPLETE\n")
    );
    assert!(run.stdout.is_empty());
    let task = trail.json(&["task", "show", &key]);
    assert_eq!(task["status"], "NOT STARTED");
    assert_eq!(task["blocked_by"][0], blocker);
    assert_eq!(
        trail
            .json(&["task", "history", &key])
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn an_unchanged_current_draft_neither_waits_for_the_lock_nor_commits() {
    let (trail, key) = task_board();
    trail.ok(&["md", "show", &key]);
    let tip = data_tip(&trail);
    let guard = trail_lock::Lock::default()
        .acquire(&trail.dir.join(".git/trail/lock"), |_| {})
        .unwrap();
    let mut command = editor(&trail, &key, r#"test -f "$1""#);
    command.env("VISUAL", "false").env("EDITOR", "false");

    let run = std::thread::scope(|scope| {
        let (send, receive) = mpsc::channel();
        scope.spawn(move || send.send(Run::of(command)).unwrap());
        let result = receive.recv_timeout(Duration::from_secs(10));
        drop(guard);
        result.expect("an unchanged draft must not wait for the writer")
    });

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.is_empty());
    assert_eq!(data_tip(&trail), tip);
    assert_eq!(fs::read_dir(temporary_path(&trail)).unwrap().count(), 0);
}

#[test]
fn equivalent_markdown_does_not_commit_and_the_draft_is_deleted() {
    let (trail, key) = task_board();
    let tip = data_tip(&trail);
    let program = make_executable(
        &trail,
        r#"
        sed 's/^title: First$/title: "First"/' "$1" > "$1.new"
        mv "$1.new" "$1"
        "#,
    );
    let mut command = edit_command(&trail, &key);
    command
        .env("VISUAL", "")
        .env("EDITOR", format!("'{}'", program.display()));

    let run = Run::of(command);

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.is_empty());
    assert_eq!(data_tip(&trail), tip);
    assert_eq!(fs::read_dir(temporary_path(&trail)).unwrap().count(), 0);
}

#[test]
fn no_editor_setting_reports_how_to_choose_one() {
    let (trail, key) = task_board();
    let command = edit_command(&trail, &key);

    let run = Run::of(command);

    assert_eq!(run.code, 1);
    assert!(run.stdout.is_empty());
    assert_eq!(
        run.stderr,
        "Error: No editor is set\nHint: Pass `--editor` or set `VISUAL` or `EDITOR`.\n"
    );
    assert_eq!(fs::read_dir(temporary_path(&trail)).unwrap().count(), 0);
}

#[test]
fn an_invalid_visual_command_is_reported_instead_of_falling_back() {
    let (trail, key) = task_board();
    let mut command = edit_command(&trail, &key);
    command.env("VISUAL", "'unfinished").env("EDITOR", "true");

    let run = Run::of(command);

    assert_eq!(run.code, 1);
    assert!(run.stdout.is_empty());
    assert_eq!(
        run.stderr,
        "Error: Couldn't read the editor command in `VISUAL`\n"
    );
    assert_eq!(fs::read_dir(temporary_path(&trail)).unwrap().count(), 0);
}

#[test]
fn a_relative_editor_path_is_resolved_under_the_directory_option() {
    let (trail, key) = task_board();
    let tools = trail.dir.join("tools");
    fs::create_dir(&tools).unwrap();
    let program = make_executable(&trail, r#"printf '\nNote from local editor.\n' >> "$1""#);
    fs::rename(program, tools.join("editor script")).unwrap();
    let mut command = edit_command(&trail, &key);
    command.current_dir(trail.fixture.root()).args([
        "-C",
        "repo",
        "--editor",
        "tools/editor script",
    ]);

    let run = Run::of(command);

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.is_empty());
    assert_eq!(
        trail.json(&["task", "show", &key])["body"],
        "Note from local editor."
    );
}

fn stale_mirror(trail: &Trail, key: &str) -> (PathBuf, String) {
    let path = trail.dir.join(format!(".trail/tasks/APP/{key}.md"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let stale = trail
        .ok(&["md", "show", key])
        .replace("title: First", "title: Old mirror");
    fs::write(&path, &stale).unwrap();
    (path, stale)
}

#[test]
fn show_ignores_a_changed_mirror_file_and_writes_no_extra_newline() {
    let (trail, key) = task_board();
    let tip = data_tip(&trail);
    let (path, stale) = stale_mirror(&trail, &key);

    let shown = trail.ok(&["md", "show", &key]);

    assert_eq!(shown, stale.replace("title: Old mirror", "title: First"));
    assert!(shown.ends_with("---\n"));
    assert_eq!(fs::read_to_string(path).unwrap(), stale);
    assert_eq!(data_tip(&trail), tip);
}

#[test]
fn edit_writes_only_the_draft_changes_not_the_old_mirror() {
    let (trail, key) = task_board();
    let (path, stale) = stale_mirror(&trail, &key);

    let run = Run::of(editor(&trail, &key, r#"printf '\nDraft body.\n' >> "$1""#));

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.is_empty());
    let shown = trail.ok(&["md", "show", &key]);
    assert!(shown.contains("title: First\n") && shown.ends_with("Draft body.\n"));
    assert_eq!(fs::read_to_string(path).unwrap(), stale);
}
