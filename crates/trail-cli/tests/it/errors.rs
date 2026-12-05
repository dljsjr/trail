use std::{
    io::{BufRead, BufReader},
    process::Stdio,
    sync::mpsc,
    thread,
    time::Duration,
};

use crate::Trail;

#[test]
fn an_unknown_flag_is_clap_s_usage_error() {
    let trail = Trail::initialized();

    let run = trail.run(&["project", "list", "--bogus"]);

    assert_eq!(run.code, 2);
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr
            .starts_with("error: unexpected argument '--bogus' found"),
        "{}",
        run.stderr
    );
    assert!(run.stderr.contains("Usage:"), "{}", run.stderr);
}

#[test]
fn a_missing_argument_or_command_gets_clap_s_usage_output() {
    let trail = Trail::initialized();

    for args in [
        &["project", "create", "APP"][..],
        &["task"],
        &[],
        &["bogus"],
    ] {
        let run = trail.run(args);

        assert_eq!(run.code, 2, "{args:?}");
        assert_eq!(run.stdout, "");
        assert!(run.stderr.contains("Usage:"), "{args:?}: {}", run.stderr);
    }
}

#[test]
fn a_malformed_value_is_clap_s_usage_error_with_our_rule() {
    let trail = Trail::initialized();

    let run = trail.run(&["project", "show", "app"]);

    assert_eq!(run.code, 2);
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr
            .starts_with("error: invalid value 'app' for '<KEY>'"),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr.contains(
            "for '<KEY>': must be 2 to 16 uppercase letters or digits, starting with a letter\n"
        ),
        "{}",
        run.stderr
    );
    assert!(run.stderr.contains("--help"), "{}", run.stderr);
}

#[test]
fn an_unknown_output_format_is_a_usage_error() {
    let trail = Trail::initialized();

    let run = trail.run(&["-f", "toon", "project", "list"]);

    assert_eq!(run.code, 2);
    assert!(
        run.stderr.starts_with(
            "error: invalid value 'toon' for '--format <FORMAT>': must be 'text' or 'json'\n"
        ),
        "{}",
        run.stderr
    );
}

#[test]
fn a_project_field_with_a_line_break_is_a_usage_error_that_names_its_flag() {
    let trail = Trail::initialized();

    for args in [
        &["project", "create", "APP", "--name", "two\nlines"][..],
        &[
            "project",
            "create",
            "APP",
            "--name",
            "App",
            "--description",
            "two\nlines",
        ],
        &[
            "project",
            "create",
            "APP",
            "--name",
            "App",
            "--when-to-read",
            "two\nlines",
        ],
    ] {
        let flag = args[args.len() - 2];
        let run = trail.run(args);

        assert_eq!(run.code, 2);
        assert_eq!(run.stdout, "");
        assert!(
            run.stderr.starts_with("error: invalid value "),
            "{}",
            run.stderr
        );
        assert!(run.stderr.contains(flag), "{}", run.stderr);
        assert!(
            run.stderr.contains(": must be a single line\n"),
            "{}",
            run.stderr
        );
    }
}

#[test]
fn a_directory_outside_any_repository_is_an_environment_error() {
    let trail = Trail::default();

    let run = trail.run_in(trail.fixture.root(), &["-C", ".", "project", "list"]);

    assert_eq!(run.code, 1);
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr.starts_with("Error: Not in a Git repository: "),
        "{}",
        run.stderr
    );
    assert_eq!(run.stderr.lines().count(), 1, "{}", run.stderr);
}

#[test]
fn a_repository_without_trail_data_says_how_to_set_it_up() {
    let trail = Trail::default();

    let run = trail.run(&["project", "list"]);

    assert_eq!(run.code, 1);
    assert_eq!(run.stdout, "");
    assert_eq!(
        run.stderr,
        "Error: Trail isn't set up in this repository\nHint: Run `trail init` to set it up.\n"
    );
}

#[test]
fn fetched_trail_data_that_was_never_joined_names_the_sync_that_joins_it() {
    let trail = Trail::default();
    let fetched = ["update-ref", "refs/trail-remotes/origin/data", "HEAD"];
    trail.git(&fetched);

    for args in [&["task", "list"][..], &["init"]] {
        let run = trail.run(args);

        assert_eq!(run.code, 1, "{args:?}");
        assert_eq!(run.stdout, "");
        assert_eq!(
            run.stderr,
            "Error: Trail isn't set up in this repository, but Git remote `origin` has Trail data\nHint: Run `trail sync origin` to join it.\n"
        );
    }
}

#[test]
fn fetched_trail_data_of_several_remotes_asks_which_one_to_join() {
    let trail = Trail::default();
    trail.git(&["update-ref", "refs/trail-remotes/origin/data", "HEAD"]);
    trail.git(&["update-ref", "refs/trail-remotes/fork/data", "HEAD"]);

    for args in [&["task", "list"][..], &["init"]] {
        let run = trail.run(args);

        assert_eq!(run.code, 1, "{args:?}");
        assert_eq!(
            run.stderr,
            "Error: Trail isn't set up in this repository, but Git remotes `fork` and `origin` have Trail data\nHint: Run `trail sync <remote>` with the remote to join.\n"
        );
    }
}

#[test]
fn a_fetched_ref_of_no_remote_trail_can_sync_with_says_how_to_delete_it() {
    let trail = Trail::default();
    trail.git(&["update-ref", "refs/trail-remotes/@mirror/data", "HEAD"]);

    let run = trail.run(&["task", "list"]);

    assert_eq!(run.code, 1);
    assert_eq!(
        run.stderr,
        "Error: Trail isn't set up in this repository, and Git ref `refs/trail-remotes/@mirror/data` isn't from a remote that Trail can sync with\nHint: Delete it with `git update-ref -d refs/trail-remotes/@mirror/data`.\n"
    );
}

#[test]
fn a_second_init_says_that_trail_is_already_set_up() {
    let trail = Trail::initialized();

    let run = trail.run(&["init"]);

    assert_eq!(run.code, 1);
    assert_eq!(run.stdout, "");
    assert_eq!(
        run.stderr,
        "Error: Trail is already set up in this repository\n"
    );
}

#[test]
fn a_missing_project_is_an_error_with_nothing_on_stdout() {
    let trail = Trail::initialized();

    let run = trail.run(&["-f", "json", "project", "show", "NOPE"]);

    assert_eq!(run.code, 1);
    assert_eq!(run.stdout, "");
    assert_eq!(
        run.stderr,
        "Error: No project has the key `NOPE`\nHint: Run `trail project list` to see the projects.\n"
    );
}

#[test]
fn a_missing_task_is_an_error_that_names_the_reference() {
    let trail = Trail::initialized();

    let run = trail.run(&["task", "show", "APP-zzzz"]);

    assert_eq!(run.code, 1);
    assert_eq!(run.stdout, "");
    assert_eq!(
        run.stderr,
        "Error: No task matches `APP-zzzz`\nHint: Run `trail task list` to see the tasks.\n"
    );
}

#[test]
fn help_and_version_go_to_stdout_and_succeed() {
    let trail = Trail::default();

    for flag in ["--help", "--version"] {
        let run = trail.run_in(trail.fixture.root(), &[flag]);

        assert_eq!(run.code, 0);
        assert_eq!(run.stderr, "");
        assert!(run.stdout.contains("trail"), "{}", run.stdout);
    }
}

#[test]
fn a_prune_expire_warning_goes_to_stderr_and_the_command_goes_on() {
    let trail = Trail::initialized();
    trail
        .fixture
        .git(&trail.dir, &["config", "gc.pruneExpire", "now"]);

    let run = trail.run(&["project", "list"]);

    assert_eq!(run.code, 0);
    assert_eq!(run.stdout, "No projects found.\n");
    assert_eq!(
        run.stderr,
        "Warning: Git setting `gc.pruneExpire` is `now`, which lets `git gc` delete new Trail data.\nHint: Set it to `never` or to at least 1 hour.\n"
    );
}

#[test]
fn waiting_for_the_lock_is_announced_on_stderr() {
    let trail = Trail::initialized();
    let holder = std::fs::File::options()
        .read(true)
        .write(true)
        .open(trail.dir.join(".git/trail/lock"))
        .unwrap();
    holder.lock().unwrap();

    let mut child = trail
        .fixture
        .command(env!("CARGO_BIN_EXE_trail"), &trail.dir)
        .args(["project", "create", "APP", "--name", "App"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stderr = child.stderr.take().unwrap();
    let (send, receive) = mpsc::channel();
    let reader = thread::spawn(move || {
        let mut notice = String::new();
        BufReader::new(stderr).read_line(&mut notice).unwrap();
        send.send(notice).unwrap();
    });
    let notice = receive.recv_timeout(Duration::from_secs(10));
    holder.unlock().unwrap();
    let output = child.wait_with_output().unwrap();
    reader.join().unwrap();

    let notice = notice.expect("no message during the lock wait");
    assert!(
        notice.starts_with("Waiting for another Trail command to finish (process "),
        "{notice}"
    );
    assert!(output.status.success());
    assert!(output.stdout.starts_with(b"APP: App\n"));
}

#[test]
fn git_configuration_cannot_select_the_reserved_identity_as_author() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let task = trail.json(&["task", "create", "-p", "APP", "-t", "Test"]);
    let key = task["key"].as_str().unwrap();
    let tip = trail.git(&["rev-parse", "refs/trail/data"]);
    trail.git(&[
        "config",
        "trail.identity",
        &trail_schema::UNASSIGNED.to_string(),
    ]);

    let run = trail.run(&["task", "update", key, "--title", "Changed"]);

    assert_eq!(run.code, 1);
    assert!(
        run.stderr.starts_with(
            "Error: Git setting `trail.identity` can't name the reserved `UNASSIGNED` identity\n"
        ),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr
            .contains("Hint: Run `git config --unset trail.identity`"),
        "{}",
        run.stderr
    );
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), tip);
}

#[test]
fn an_unknown_assignee_name_is_a_command_error() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let task = trail.json(&["task", "create", "-p", "APP", "-t", "Test"]);
    let key = task["key"].as_str().unwrap();

    let run = trail.run(&["task", "update", key, "-a", "none"]);

    assert_eq!(run.code, 1);
    assert_eq!(run.stderr, "Error: No identity matches `none`\n");
    assert!(run.stdout.is_empty());
}

#[test]
fn assigning_and_unassigning_at_once_is_a_usage_error() {
    let trail = Trail::default();
    let run = trail.run(&[
        "task",
        "update",
        "APP-abcd",
        "--unassign",
        "--assignee",
        "Someone",
    ]);

    assert_eq!(run.code, 2);
    assert!(run.stderr.contains("cannot be used with"), "{}", run.stderr);
    assert!(run.stderr.contains("--unassign"), "{}", run.stderr);
    assert!(run.stderr.contains("--assignee <NAME>"), "{}", run.stderr);
}

#[test]
fn the_command_list_describes_each_command_in_plain_words() {
    let trail = Trail::default();

    let run = trail.run_in(trail.fixture.root(), &["--help"]);

    for (command, message) in [
        ("init", "Set up Trail in this repository"),
        (
            "import-legacy",
            "Import tasks from a committed legacy Trail snapshot",
        ),
    ] {
        assert!(
            run.stdout.lines().any(|line| {
                line.trim_start()
                    .split_once(' ')
                    .is_some_and(|(name, help)| name == command && help.trim_start() == message)
            }),
            "{}",
            run.stdout
        );
    }
    let run = trail.run_in(trail.fixture.root(), &["task", "--help"]);
    assert!(
        run.stdout
            .contains("pickup    Start a task and assign it to you\n"),
        "{}",
        run.stdout
    );
}

#[test]
fn a_bad_identity_setting_stops_a_read_only_when_it_has_an_edit_to_import() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    trail
        .fixture
        .git(&trail.dir, &["config", "trail.identity", "BAD"]);

    trail.ok(&["project", "list"]);
    let file = trail.dir.join(".trail/tasks/APP/PROJECT.md");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("name: App", "name: Edited")).unwrap();
    let run = trail.run(&["project", "list"]);

    assert_eq!(run.code, 1, "{}", run.stdout);
    assert!(
        run.stderr
            .starts_with("Error: Git setting `trail.identity` isn't a valid identity ID\n"),
        "{}",
        run.stderr
    );
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("name: Edited")
    );
}

#[test]
fn a_bad_identity_setting_names_the_setting_and_then_the_rule_that_it_breaks() {
    let trail = Trail::initialized();
    trail
        .fixture
        .git(&trail.dir, &["config", "trail.identity", "BAD"]);

    let run = trail.run(&["project", "create", "APP", "--name", "App"]);

    assert_eq!(run.code, 1);
    assert_eq!(
        run.stderr,
        "Error: Git setting `trail.identity` isn't a valid identity ID\nCaused by: The value has 3 characters instead of 52\nHint: Fix the value, or run `git config --unset trail.identity` to get a new identity.\n"
    );
}

#[test]
fn init_without_a_git_user_name_names_the_setting() {
    let trail = Trail::default();
    std::fs::write(
        trail.fixture.root().join("gitconfig"),
        "[user]\n\temail = test@example.com\n",
    )
    .unwrap();

    let run = trail.run(&["init"]);

    assert_eq!(run.code, 1);
    assert_eq!(
        run.stderr,
        "Error: Git setting `user.name` isn't set\nHint: Trail uses your Git name and email as your identity. Run `git config --global user.name \"Your Name\"`.\n"
    );
}

#[test]
fn a_bad_durability_setting_names_the_values_that_work() {
    let trail = Trail::initialized();
    trail
        .fixture
        .git(&trail.dir, &["config", "trail.durability", "sometimes"]);

    let run = trail.run(&["project", "list"]);

    assert_eq!(run.code, 1);
    assert_eq!(
        run.stderr,
        "Error: Git setting `trail.durability` must be `on` or `off`, not `sometimes`\n"
    );
}

#[test]
fn a_bad_task_key_is_a_usage_error_that_shows_the_form() {
    let trail = Trail::initialized();

    let run = trail.run(&["task", "show", "bad key"]);

    assert_eq!(run.code, 2);
    assert!(
        run.stderr
            .starts_with("error: invalid value 'bad key' for '<TASK>'"),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr
            .contains("for '<TASK>': must be a task key or a task ID\n"),
        "{}",
        run.stderr
    );
}

#[test]
fn argument_help_is_one_short_line() {
    let trail = Trail::default();

    let create = trail.run_in(trail.fixture.root(), &["task", "create", "--help"]);
    let update = trail.run_in(trail.fixture.root(), &["task", "update", "--help"]);

    for line in [
        "-p, --project <PROJECT>    The project key, for example APP\n",
        "-t, --title <TITLE>        The task title\n",
        "--parent <PARENT>      The parent task, for a subtask\n",
    ] {
        assert!(create.stdout.contains(line), "{}", create.stdout);
    }
    for line in [
        "<TASK>  The task key (APP-9dv4) or ID\n",
        "-t, --title <TITLE>        The new title\n",
        "-a, --assignee <NAME>      The identity name or ID to assign\n",
        "--unassign             Leave the task unassigned\n",
    ] {
        assert!(update.stdout.contains(line), "{}", update.stdout);
    }
}

#[test]
fn several_causes_print_as_a_numbered_list_under_caused_by() {
    let trail = Trail::initialized();
    let commit = trail.replace_config(r#"{"format":1,"store":"short"}"#);

    let run = trail.run(&["project", "list"]);

    assert_eq!(run.code, 1);
    assert_eq!(
        run.stderr,
        format!(
            "Error: Trail data is damaged: config.json in commit {commit} isn't valid\nCaused by:\n1: Key `store` in config.json isn't valid\n2: The value has 5 characters instead of 26\n"
        )
    );
}

#[test]
fn a_stored_change_to_an_unknown_field_is_damaged() {
    let trail = Trail::initialized();
    let key = crate::sync::new_task(&trail, "First");
    let entity = crate::sync::append_unknown_task_field(&trail, &key).entity();

    let run = trail.run(&["task", "show", &key]);

    assert_eq!(run.code, 1, "{}", run.stdout);
    assert!(run.stdout.is_empty());
    assert!(
        run.stderr.starts_with(&format!(
            "Error: Trail data is damaged: the history of item {entity} isn't valid\n"
        )),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr.contains("Unknown field `unlisted`"),
        "{}",
        run.stderr
    );
}

#[test]
fn a_complete_history_in_the_wrong_directory_is_damaged() {
    use trail_op::EntityType;
    use trail_store::Store;

    let trail = Trail::initialized();
    let key = crate::sync::new_task(&trail, "First");
    let task = trail.json(&["task", "show", &key]);
    let entity = task["id"].as_str().unwrap().parse().unwrap();
    let wrong = "0".repeat(52).parse().unwrap();
    let store = Store::open(trail.backend()).unwrap();
    let records = store
        .snapshot()
        .unwrap()
        .log(EntityType::Task, entity)
        .unwrap()
        .unwrap()
        .records;
    let create = records[0].id();
    trail_testkit::replace_log(&trail.backend(), EntityType::Task, wrong, records);

    let run = trail.run(&["task", "show", &key]);

    assert_eq!(run.code, 1);
    assert_eq!(run.stdout, "");
    assert_eq!(
        run.stderr,
        format!(
            "Error: Trail data is damaged: the history of item {wrong} isn't valid\nCaused by: Change {create} belongs to another item\n"
        )
    );
}

#[test]
fn a_log_from_a_newer_trail_stops_reads_and_writes() {
    let trail = Trail::initialized();
    let key = crate::sync::new_task(&trail, "First");
    let task = trail.json(&["task", "show", &key]);
    let entity = task["id"].as_str().unwrap().parse().unwrap();
    let author = task["reporter"]["id"].as_str().unwrap();
    let nonce = trail_nonce::Nonce::generate().unwrap();
    let record = format!(
        r#"{{"author":"{author}","entity":"{entity}","lamport":2,"nonce":"{nonce}","op":"teleport","payload":{{}},"source":"command","ts":0,"type":"task","v":1}}"#
    );
    trail_testkit::append_unchecked_record(
        || trail.backend(),
        trail_op::EntityType::Task,
        entity,
        record.as_bytes(),
    );
    let tip = trail.git(&["rev-parse", "refs/trail/data"]);
    for args in [
        &["task", "show", key.as_str()][..],
        &["task", "update", key.as_str(), "--title", "Other"],
    ] {
        let run = trail.run(args);
        assert_eq!(run.code, 1, "{args:?}: {}", run.stderr);
        assert_eq!(run.stdout, "");
        assert_eq!(
            run.stderr,
            "Error: Trail data was written by a newer version of Trail\nHint: Update Trail.\n"
        );
        assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), tip);
    }
}

#[test]
fn a_config_from_a_newer_trail_says_so_and_not_that_data_is_damaged() {
    let trail = Trail::initialized();
    trail.replace_config(r#"{"format":2,"store":"00000000000000000000000000"}"#);

    let run = trail.run(&["project", "list"]);

    assert_eq!(run.code, 1);
    assert_eq!(
        run.stderr,
        "Error: This repository's Trail data was written by a newer version of Trail (format 2)\nHint: Update Trail.\n"
    );
}

#[test]
fn a_reftable_repository_gets_a_hint_with_the_command_that_converts_it() {
    let trail = Trail::default();
    let repo = trail.fixture.root().join("reftable");
    trail.fixture.git(
        trail.fixture.root(),
        &["init", "-q", "--ref-format=reftable", "reftable"],
    );

    let run = trail.run_in(&repo, &["init"]);

    assert_eq!(run.code, 1);
    assert_eq!(
        run.stderr,
        format!(
            "Error: The repository at {} uses reftable refs, which Trail doesn't support\nHint: Convert it with `git refs migrate --ref-format=files`.\n",
            repo.join(".git").display()
        )
    );
}

#[test]
fn a_sha256_repository_gets_a_hint_with_the_format_trail_supports() {
    let trail = Trail::default();
    let repo = trail.fixture.root().join("sha256");
    trail.fixture.git(
        trail.fixture.root(),
        &["init", "-q", "--object-format=sha256", "sha256"],
    );

    let run = trail.run_in(&repo, &["init"]);

    assert_eq!(run.code, 1);
    assert_eq!(
        run.stderr,
        format!(
            "Error: The repository at {} uses the sha256 object format, which Trail doesn't support\nHint: Create the repository with `git init --object-format=sha1`.\n",
            repo.join(".git").display()
        )
    );
}

#[test]
fn a_task_file_record_from_a_newer_trail_says_to_update_trail() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let record = std::fs::read_dir(trail.dir.join(".git/trail/files"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let bytes = std::fs::read(&record).unwrap();
    let header = bytes.iter().position(|&byte| byte == b'\n').unwrap();
    std::fs::write(
        &record,
        [b"trail-file-manifest 2".as_slice(), &bytes[header..]].concat(),
    )
    .unwrap();

    let run = trail.run(&["project", "list"]);

    assert_eq!(run.code, 1);
    assert_eq!(
        run.stderr,
        format!(
            "Error: Trail's record of the task files was written by a newer version of Trail: {}\nHint: Update Trail.\n",
            record.display()
        )
    );
}

#[test]
fn an_update_with_nothing_to_change_hints_at_the_options() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let key = trail.json(&["task", "create", "-p", "APP", "-t", "Task"])["key"]
        .as_str()
        .unwrap()
        .to_owned();

    let run = trail.run(&["task", "update", &key]);

    assert_eq!(run.code, 1);
    assert_eq!(
        run.stderr,
        "Error: Nothing to update\nHint: Give at least one field to change, such as `--status` or `--title`.\n"
    );
}

#[test]
fn a_parent_mistake_says_which_one_and_how_to_fix_it() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let parent = trail.json(&["task", "create", "-p", "APP", "-t", "Parent"])["key"]
        .as_str()
        .unwrap()
        .to_owned();

    let without_parent = trail.run(&["task", "create", "-p", "APP", "-t", "x", "-k", "SUBTASK"]);
    let not_a_subtask = trail.run(&[
        "task", "create", "-p", "APP", "-t", "x", "-k", "TASK", "--parent", &parent,
    ]);

    assert_eq!(
        without_parent.stderr,
        "Error: A subtask needs a parent\nHint: Add `--parent <task>`.\n"
    );
    assert_eq!(
        not_a_subtask.stderr,
        "Error: Only a subtask can have a parent\nHint: Leave out `--kind`, or use `--kind SUBTASK`.\n"
    );
}

#[test]
fn completing_a_task_through_update_points_to_task_complete() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let key = trail.json(&["task", "create", "-p", "APP", "-t", "Task"])["key"]
        .as_str()
        .unwrap()
        .to_owned();

    let run = trail.run(&["task", "update", &key, "-s", "COMPLETE"]);

    assert_eq!(
        run.stderr,
        "Error: A completed task needs a resolution\nHint: Use `trail task complete <task> --resolution DONE` instead.\n"
    );
}

#[test]
fn an_empty_title_is_clap_s_usage_error_with_our_rule() {
    let trail = Trail::initialized();

    let run = trail.run(&["task", "create", "-p", "APP", "-t", ""]);

    assert_eq!(run.code, 2);
    assert!(
        run.stderr
            .starts_with("error: invalid value '' for '--title <TITLE>': can't be empty\n"),
        "{}",
        run.stderr
    );
}

#[test]
fn a_prune_expire_value_that_trail_does_not_understand_gets_a_warning_and_a_hint() {
    let trail = Trail::initialized();
    trail
        .fixture
        .git(&trail.dir, &["config", "gc.pruneExpire", "garbage"]);

    let run = trail.run(&["project", "list"]);

    assert_eq!(run.code, 0);
    assert_eq!(
        run.stderr,
        "Warning: Git setting `gc.pruneExpire` has a value Trail doesn't understand: `garbage`.\nHint: Set it to `never` or to at least 1 hour, so `git gc` keeps new Trail data.\n"
    );
}

#[test]
fn project_and_global_help_use_plain_words() {
    let trail = Trail::default();
    let root = trail.fixture.root();

    let global = trail.run_in(root, &["--help"]).stdout;
    let project = trail.run_in(root, &["project", "--help"]).stdout;
    let create = trail.run_in(root, &["project", "create", "--help"]).stdout;
    let list = trail.run_in(root, &["task", "list", "--help"]).stdout;
    let task = trail.run_in(root, &["task", "--help"]).stdout;

    for (help, line) in [
        (
            &global,
            "-C, --directory <DIR>  Run as if Trail was started in <DIR> [default: .]\n",
        ),
        (&project, "list    List projects\n"),
        (&project, "show    Show a project\n"),
        (&create, "--name <NAME>                  The project name\n"),
        (
            &create,
            "--description <DESCRIPTION>    A short description\n",
        ),
        (
            &create,
            "--when-to-read <WHEN_TO_READ>  When to read this project, for example \"Use for release work\"\n",
        ),
        (
            &list,
            "-p, --project <PROJECT>  Only tasks in this project\n",
        ),
        (&task, "show      Show a task\n"),
    ] {
        assert!(help.contains(line), "{line:?} not in:\n{help}");
    }
}

#[test]
fn a_closed_stdout_pipe_ends_the_command_quietly_with_the_sigpipe_status() {
    let trail = Trail::initialized();
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);

    let output = trail
        .fixture
        .command(env!("CARGO_BIN_EXE_trail"), &trail.dir)
        .args(["project", "list"])
        .stdout(writer)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(141));
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "");
}
