use std::{fs, path::PathBuf, sync::mpsc, time::Duration};

use trail_file_manifest::{FileBase, Manifest, ManifestFile, PinState, Pinned, WriteIntent};

use crate::{Run, Trail};

fn task_file(title: &str) -> (Trail, String, PathBuf) {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let key = trail.json(&["task", "create", "-p", "APP", "-t", title])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = trail.dir.join(format!(".trail/tasks/APP/{key}.md"));
    (trail, key, path)
}

fn manifest_file(trail: &Trail) -> ManifestFile {
    ManifestFile::for_working_tree(&trail.dir.join(".git"), &trail.dir)
}

#[test]
fn an_edit_after_an_interrupted_write_uses_both_recorded_bases() {
    let (trail, key, path) = task_file("Original");
    let manifest = manifest_file(&trail);
    let first = manifest.load().unwrap().unwrap();
    trail.ok(&[
        "task",
        "update",
        &key,
        "--title",
        "Written by interrupted render",
    ]);
    let second = manifest.load().unwrap().unwrap();
    let second_contents = fs::read_to_string(&path).unwrap();
    trail.ok(&["task", "update", &key, "--title", "Current tip"]);
    let relative = format!("APP/{key}.md");
    manifest
        .save(&Manifest {
            intent: Some(WriteIntent {
                tips: second.tips,
                files: [(relative.clone(), second.files[&relative].hash)].into(),
            }),
            ..first
        })
        .unwrap();
    fs::write(&path, format!("{second_contents}\nA hand-edited body\n")).unwrap();

    let shown = trail.json(&["task", "show", &key]);

    assert_eq!(shown["title"], "Current tip");
    assert_eq!(shown["body"], "A hand-edited body");
    let history = trail.json(&["task", "history", &key]);
    let history = history.as_array().unwrap();
    assert_eq!(
        history
            .iter()
            .filter(|change| change["source"] == "manual_edit")
            .count(),
        1
    );
}

#[test]
fn the_first_import_without_a_local_identity_records_both_writes_in_the_index() {
    let (trail, key, path) = task_file("Task");
    let old_identity = trail.git(&["config", "trail.identity"]);
    trail.git(&["config", "--unset", "trail.identity"]);
    let original = fs::read_to_string(&path).unwrap();
    fs::write(&path, original.replace("title: Task", "title: Edited")).unwrap();

    let history = trail.json(&["task", "history", &key]);

    let identity = trail.git(&["config", "trail.identity"]);
    assert_ne!(identity, old_identity);
    let edited = &history[1];
    assert_eq!(edited["author"]["id"], identity);
    assert_eq!(edited["source"], "manual_edit");
    let tasks_tip = trail.git(&["rev-parse", "refs/trail/tasks"]);
    let identities_tip = trail.git(&["rev-parse", "refs/trail/identities"]);
    let index = fs::read_to_string(trail.dir.join(".git/trail/opindex")).unwrap();
    assert!(
        index
            .lines()
            .any(|line| line == format!("I {} {tasks_tip}", edited["id"].as_str().unwrap()))
    );
    let identity_line = format!("T identity {identities_tip}");
    let task_line = format!("T task {tasks_tip}");
    assert!(index.find(&identity_line).unwrap() < index.find(&task_line).unwrap());
}

#[test]
fn a_pending_check_uses_the_old_base_and_does_not_repeat_an_import() {
    let (trail, key, path) = task_file("First");
    let manifest = manifest_file(&trail);
    let old = manifest.load().unwrap().unwrap();
    let text = fs::read_to_string(&path)
        .unwrap()
        .replace("title: First", "title: Imported");
    fs::write(&path, &text).unwrap();
    assert_eq!(trail.json(&["task", "show", &key])["title"], "Imported");

    let mut current = manifest.load().unwrap().unwrap();
    let relative = format!("APP/{key}.md");
    current
        .files
        .insert(relative.clone(), old.files[&relative].clone());
    current.pinned.insert(
        relative.clone(),
        Pinned {
            entity: old.files[&relative].entity,
            base: Some(FileBase {
                written: old.tips,
                interrupted: None,
            }),
            state: PinState::PendingCheck,
        },
    );
    manifest.save(&current).unwrap();
    fs::write(&path, format!("{text}\nLate body edit\n")).unwrap();

    let shown = trail.json(&["task", "show", &key]);

    assert_eq!(shown["title"], "Imported");
    assert_eq!(shown["body"], "Late body edit");
    let history = trail.json(&["task", "history", &key]);
    assert_eq!(history.as_array().unwrap().len(), 3);
    assert_eq!(history[2]["source"], "manual_edit");
    assert_eq!(history[2]["set"]["body"], "Late body edit");
}

#[test]
fn a_read_after_import_does_not_wait_for_the_write_lock() {
    let (trail, key, path) = task_file("First");
    let text = fs::read_to_string(&path)
        .unwrap()
        .replace("title: First", "title: Edited");
    fs::write(&path, text).unwrap();
    assert_eq!(trail.json(&["task", "show", &key])["title"], "Edited");
    let run = run_while_write_locked(&trail, &["task", "show", &key]);

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(run.stderr, "");
    assert!(run.stdout.contains("Edited"));
}

#[test]
fn a_read_of_an_unchanged_held_file_does_not_wait_for_the_write_lock() {
    let (trail, key, path) = task_file("First");
    fs::write(&path, "invalid page").unwrap();
    assert_eq!(trail.run(&["task", "show", &key]).code, 1);

    let run = run_while_write_locked(&trail, &["task", "show", &key]);

    assert_eq!(run.code, 1);
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr
            .contains("The file doesn't start with a `---` line"),
        "{}",
        run.stderr
    );
    assert!(!run.stderr.contains("Waiting"));
}

#[test]
fn a_saved_held_reason_prints_every_cause_without_the_write_lock() {
    let (trail, key, path) = task_file("First");
    let text = fs::read_to_string(&path)
        .unwrap()
        .replace("priority: MEDIUM", "priority: URGENT");
    fs::write(&path, text).unwrap();
    let args = ["task", "show", &key];
    let first = trail.run(&args);
    assert_eq!(first.code, 1);
    assert!(
        first
            .stderr
            .contains("The value isn't in Trail's vocabulary"),
        "{}",
        first.stderr
    );
    assert!(first.stderr.contains("must be"), "{}", first.stderr);

    let saved = run_while_write_locked(&trail, &args);

    assert_eq!(saved.code, first.code);
    assert_eq!(saved.stderr, first.stderr);
}

fn run_while_write_locked(trail: &Trail, args: &[&str]) -> Run {
    let guard = trail_lock::Lock::default()
        .acquire(&trail.dir.join(".git/trail/lock"), |_| {})
        .unwrap();
    std::thread::scope(|scope| {
        let (sent, received) = mpsc::channel();
        scope.spawn(move || sent.send(trail.run(args)).unwrap());
        let result = received.recv_timeout(Duration::from_secs(10));
        drop(guard);
        result.expect("an unchanged file must not make a read wait for the write lock")
    })
}

#[test]
fn show_of_a_clean_task_does_not_import_an_edit_to_another_task() {
    let (trail, key, path) = task_file("First");
    let next = trail.json(&["task", "create", "-p", "APP", "-t", "Second"]);
    let other = next["key"].as_str().unwrap();
    let text = fs::read_to_string(&path)
        .unwrap()
        .replace("title: First", "title: Edited");
    fs::write(&path, text).unwrap();
    let tip = trail.git(&["rev-parse", "refs/trail/tasks"]);

    let shown = trail.json(&["task", "show", other]);

    assert_eq!(shown["title"], "Second");
    assert_eq!(trail.git(&["rev-parse", "refs/trail/tasks"]), tip);
    assert_eq!(trail.json(&["task", "show", &key])["title"], "Edited");
}

#[test]
fn a_project_show_imports_a_project_file_edit() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "Application"]);
    let path = trail.dir.join(".trail/tasks/APP/PROJECT.md");
    let text = fs::read_to_string(&path)
        .unwrap()
        .replace("name: Application", "name: Program");
    fs::write(&path, text).unwrap();

    let shown = trail.json(&["project", "show", "APP"]);

    assert_eq!(shown["name"], "Program");
    assert!(fs::read_to_string(path).unwrap().contains("name: Program"));
}

#[test]
fn a_hand_edit_cannot_unset_the_required_task_fields() {
    let (trail, key, path) = task_file("First");
    let original = fs::read_to_string(&path).unwrap();
    let tip = trail.git(&["rev-parse", "refs/trail/tasks"]);
    for field in ["title", "status", "priority", "reporter"] {
        let prefix = format!("{field}: ");
        let line = original
            .lines()
            .find(|line| line.starts_with(&prefix))
            .unwrap();
        let edited = original.replacen(line, &format!("{prefix}null"), 1);
        fs::write(&path, &edited).unwrap();

        let refused = trail.run(&["task", "show", &key]);
        assert_eq!(refused.code, 1, "{field}: {}", refused.stdout);
        assert!(
            refused.stderr.contains(&format!("field `{field}`")),
            "{}",
            refused.stderr
        );
        assert!(
            refused.stderr.contains("This field can't be unset"),
            "{}",
            refused.stderr
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), edited);
        assert_eq!(trail.git(&["rev-parse", "refs/trail/tasks"]), tip);
    }
}

#[test]
fn a_project_requires_its_name_but_a_hand_edit_can_unset_an_optional_description() {
    let trail = Trail::initialized();
    trail.ok(&[
        "project",
        "create",
        "APP",
        "--name",
        "App",
        "--description",
        "Description",
    ]);
    let path = trail.dir.join(".trail/tasks/APP/PROJECT.md");
    let original = fs::read_to_string(&path).unwrap();
    let invalid = original.replace("name: App", "name: null");
    fs::write(&path, &invalid).unwrap();

    let refused = trail.run(&["project", "show", "APP"]);
    assert_eq!(refused.code, 1, "{}", refused.stdout);
    assert!(
        refused.stderr.contains("This field can't be unset"),
        "{}",
        refused.stderr
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), invalid);

    let cleared = original.replace("description: Description", "description: null");
    fs::write(&path, cleared).unwrap();
    let shown = trail.json(&["project", "show", "APP"]);
    assert_eq!(shown["name"], "App");
    assert!(shown["description"].is_null());
    assert!(!fs::read_to_string(path).unwrap().contains("description:"));
}

#[test]
fn every_existing_task_edit_refuses_the_held_file_without_writing() {
    let (trail, key, path) = task_file("First");
    let held = "invalid page";
    fs::write(&path, held).unwrap();
    let before = trail.git(&[
        "for-each-ref",
        "--format=%(refname) %(objectname)",
        "refs/trail/",
    ]);
    let edit_commands: &[&[&str]] = &[
        &["task", "update", &key, "--priority", "HIGH"],
        &["task", "pickup", &key],
        &["task", "complete", &key, "--resolution", "DONE"],
        &["task", "reopen", &key],
    ];
    let expected_error = format!(
        "Error: Can't change task `{key}` while its file has an edit Trail can't import: {}\n\
         Caused by: The file doesn't start with a `---` line\n\
         Hint: Fix the task file, or delete it and Trail will write it again.\n",
        path.display()
    );

    for command in edit_commands {
        let run = trail.run(command);
        assert_eq!(run.code, 1, "{command:?}: {}", run.stderr);
        assert_eq!(run.stdout, "", "{command:?}");
        assert_eq!(run.stderr, expected_error, "{command:?}");
        assert_eq!(
            trail.git(&[
                "for-each-ref",
                "--format=%(refname) %(objectname)",
                "refs/trail/"
            ]),
            before
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), held);
    }
}

#[test]
fn fixing_a_held_file_imports_its_edit_before_the_next_task_write() {
    let (trail, key, path) = task_file("First");
    let original = fs::read_to_string(&path).unwrap();
    fs::write(&path, "invalid page").unwrap();
    let held = trail.run(&["task", "show", &key]);
    assert_eq!(held.code, 1, "{}", held.stderr);
    assert!(
        held.stderr
            .contains("while its file has an edit Trail can't import")
    );
    fs::write(
        &path,
        original.replace("title: First", "title: Fixed by hand"),
    )
    .unwrap();

    let updated = trail.json(&["task", "update", &key, "--priority", "HIGH"]);

    assert_eq!(updated["title"], "Fixed by hand");
    assert_eq!(updated["priority"], "HIGH");
    let history = trail.json(&["task", "history", &key]);
    assert_eq!(history.as_array().unwrap().len(), 3);
    assert_eq!(history[1]["source"], "manual_edit");
    assert_eq!(history[1]["set"]["title"], "Fixed by hand");
    assert_eq!(history[2]["source"], "command");
    assert_eq!(history[2]["set"]["priority"], "HIGH");
}

#[test]
fn a_failed_locked_write_still_reports_held_files() {
    let (trail, key, path) = task_file("First");
    let second = trail.json(&["task", "create", "-p", "APP", "-t", "Second"]);
    let other = trail.dir.join(format!(
        ".trail/tasks/APP/{}.md",
        second["key"].as_str().unwrap()
    ));
    fs::write(&path, "bad first file").unwrap();
    fs::write(&other, "bad second file").unwrap();

    let run = trail.run(&["task", "update", &key, "--priority", "HIGH"]);

    assert_eq!(run.code, 1);
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr.contains(&format!(
            "Warning: Couldn't import an edit to a task file: {}.",
            other.display()
        )),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr
            .contains("Caused by: The file doesn't start with a `---` line")
    );
    assert!(
        run.stderr
            .contains("Hint: Fix the task file, or delete it and Trail will write it again.")
    );
    assert_eq!(fs::read_to_string(path).unwrap(), "bad first file");
    assert_eq!(fs::read_to_string(other).unwrap(), "bad second file");
}

#[test]
fn a_locked_command_refuses_a_manifest_with_an_unreadable_tip() {
    let (trail, key, _) = task_file("First");
    let manifest = manifest_file(&trail);
    let mut current = manifest.load().unwrap().unwrap();
    let before = trail.git(&["rev-parse", "refs/trail/tasks"]);
    let missing = [0xff; 20].into();
    current.tips.tasks = Some(missing);
    manifest.save(&current).unwrap();

    let run = trail.run(&["task", "update", &key, "--priority", "HIGH"]);

    assert_eq!(run.code, 1);
    assert_eq!(run.stdout, "");
    assert!(run.stderr.contains(&missing.to_string()));
    assert_eq!(trail.git(&["rev-parse", "refs/trail/tasks"]), before);
}

#[test]
fn a_file_edit_is_committed_even_if_the_command_it_precedes_is_refused() {
    let (trail, key, path) = task_file("First");
    let text = fs::read_to_string(&path)
        .unwrap()
        .replace("title: First", "title: Kept");
    fs::write(&path, text).unwrap();

    let run = trail.run(&["project", "create", "APP", "--name", "Duplicate"]);

    assert_eq!(run.code, 1);
    assert!(run.stderr.contains("Project `APP` already exists"));
    assert_eq!(run.stdout, "");
    assert!(fs::read_to_string(&path).unwrap().contains("title: Kept"));
    let history = trail.json(&["task", "history", &key]);
    assert_eq!(history.as_array().unwrap().len(), 2);
    assert_eq!(history[1]["source"], "manual_edit");
}

#[test]
fn list_imports_a_file_before_filtering_the_task() {
    let (trail, key, path) = task_file("First");
    let text = fs::read_to_string(&path)
        .unwrap()
        .replace("status: NOT STARTED", "status: IN PROGRESS");
    fs::write(&path, text).unwrap();

    let listed = trail.json(&["task", "list", "--status", "IN PROGRESS"]);

    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["key"], key);
    assert_eq!(listed[0]["status"], "IN PROGRESS");
}

#[test]
fn deleting_a_held_file_unblocks_its_task_without_importing_anything() {
    let (trail, key, path) = task_file("First");
    fs::write(&path, "invalid page").unwrap();
    assert_eq!(trail.run(&["task", "show", &key]).code, 1);
    fs::remove_file(&path).unwrap();

    assert_eq!(trail.json(&["task", "show", &key])["title"], "First");
    assert!(path.exists());
    assert_eq!(
        trail
            .json(&["task", "history", &key])
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_task_with_newer_data_holds_an_edit_and_keeps_the_file() {
    use trail_op::{CanonicalObject, EntityType, OpKind, Operation, Source};

    let (trail, key, path) = task_file("First");
    let view = trail.json(&["task", "show", &key]);
    let newer = Operation {
        entity_type: EntityType::Task,
        kind: OpKind::SetBody,
        entity: Some(view["id"].as_str().unwrap().parse().unwrap()),
        lamport: 2,
        author: Some(view["reporter"]["id"].as_str().unwrap().parse().unwrap()),
        nonce: Some(trail_nonce::Nonce::generate()),
        ts: 1_796_000_000_000,
        source: Source::Command,
        resolves: vec![],
        meta: None,
        payload: CanonicalObject::from_bytes(br#"{"body":"example"}"#).unwrap(),
    }
    .encode()
    .unwrap();
    let bytes = std::str::from_utf8(newer.as_bytes())
        .unwrap()
        .replace(r#""op":"set_body""#, r#""op":"future_change""#);
    let newer = trail_op::Record::parse(bytes.as_bytes()).unwrap();
    trail_testkit::append_records(
        || {
            let checked =
                trail_repo_check::check(trail_discover::discover(&trail.dir).unwrap()).unwrap();
            trail_backend_gix::Git::open(&checked, trail_fsync::Durability::Off).unwrap()
        },
        &[newer],
    );
    let edit = fs::read_to_string(&path)
        .unwrap()
        .replace("title: First", "title: Edited");
    fs::write(&path, &edit).unwrap();
    let tip = trail.git(&["rev-parse", "refs/trail/tasks"]);

    let run = trail.run(&["task", "show", &key]);

    assert_eq!(run.code, 1);
    assert!(
        run.stderr.contains("newer version of Trail"),
        "{}",
        run.stderr
    );
    assert!(run.stderr.contains("Hint: Update Trail."), "{}", run.stderr);
    let saved = run_while_write_locked(&trail, &["task", "show", &key]);
    assert_eq!(saved.code, 1);
    assert_eq!(saved.stderr, run.stderr);
    assert_eq!(fs::read_to_string(path).unwrap(), edit);
    assert_eq!(trail.git(&["rev-parse", "refs/trail/tasks"]), tip);
}

#[test]
fn a_locked_write_imports_an_edit_before_its_own_change() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let created = trail.json(&["task", "create", "-p", "APP", "-t", "Original"]);
    let key = created["key"].as_str().unwrap();
    let path = trail.dir.join(format!(".trail/tasks/APP/{key}.md"));
    let original = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        original.replace("title: Original", "title: Edited in the file"),
    )
    .unwrap();

    let updated = trail.json(&["task", "update", key, "--priority", "HIGH"]);

    assert_eq!(updated["title"], "Edited in the file");
    assert_eq!(updated["priority"], "HIGH");
    let history = trail.json(&["task", "history", key]);
    let history = history.as_array().unwrap();
    assert_eq!(history.len(), 3);
    assert_eq!(history[1]["source"], "manual_edit");
    assert_eq!(history[2]["source"], "command");
    assert_eq!(history[1]["author"], history[2]["author"]);
    assert!(fs::read_to_string(path).unwrap().contains("priority: HIGH"));
}

#[test]
fn show_imports_a_changed_task_file_before_printing_it() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let created = trail.json(&["task", "create", "-p", "APP", "-t", "Original"]);
    let key = created["key"].as_str().unwrap();
    let path = trail.dir.join(format!(".trail/tasks/APP/{key}.md"));
    let original = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        original.replace("title: Original", "title: Edited on a read"),
    )
    .unwrap();

    assert_eq!(
        trail.json(&["task", "show", key])["title"],
        "Edited on a read"
    );
    let history = trail.json(&["task", "history", key]);
    assert_eq!(history.as_array().unwrap().len(), 2);
    assert_eq!(history[1]["source"], "manual_edit");
}

#[test]
fn creating_a_task_writes_its_file_in_the_discovered_working_tree() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    fs::create_dir(trail.dir.join("sub")).unwrap();

    let result = trail.run_in(
        trail.fixture.root(),
        &[
            "-C", "repo/sub", "-f", "json", "task", "create", "-p", "APP", "-t", "Rendered",
        ],
    );

    assert_eq!(result.code, 0, "{}", result.stderr);
    assert_eq!(result.stderr, "");
    let task: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    let key = task["key"].as_str().unwrap();
    let tasks = trail.dir.join(".trail/tasks");
    let contents = fs::read_to_string(tasks.join("APP").join(format!("{key}.md"))).unwrap();
    assert!(contents.contains("\ntitle: Rendered\n"), "{contents}");
    assert_eq!(fs::read_to_string(tasks.join(".gitignore")).unwrap(), "*\n");
}
