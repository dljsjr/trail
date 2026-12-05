use std::{collections::HashMap, fs, path::PathBuf, sync::mpsc, time::Duration};

use trail_file_manifest::{Intended, Manifest, ManifestFile};
use trail_id::EntityId;
use trail_jcs::Value;
use trail_nonce::Nonce;
use trail_op::{Author, EntityType, OpKind, Operation, OperationData, Origin, Record, Subject};
use trail_schema::fields;
use trail_testkit::append_records;

use crate::{Run, Trail};

mod rule_notes;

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
fn an_edit_of_a_file_from_an_interrupted_write_is_rejected() {
    let (trail, key, path) = task_file("Original");
    let manifest = manifest_file(&trail);
    let first = manifest.load().unwrap().unwrap();
    trail.ok(&[
        "task",
        "update",
        &key,
        "--title",
        "Written by the interrupted write",
    ]);
    let second = manifest.load().unwrap().unwrap();
    let written = fs::read_to_string(&path).unwrap();
    trail.ok(&["task", "update", &key, "--title", "Current"]);
    let current = fs::read_to_string(&path).unwrap();
    let relative = format!("APP/{key}.md");
    let entry = &second.files[relative.as_str()];
    manifest
        .save(&Manifest {
            intended: [(
                relative.parse().unwrap(),
                Intended {
                    entity: entry.entity,
                    hash: entry.hash,
                },
            )]
            .into(),
            ..first
        })
        .unwrap();
    let edited = format!("{written}\nA hand-edited body\n");
    fs::write(&path, &edited).unwrap();

    let run = trail.run(&["task", "show", &key]);

    assert_eq!(run.code, 1, "{}", run.stdout);
    let [saved] = crate::rejection::saved_copies(&trail).try_into().unwrap();
    assert_eq!(fs::read_to_string(saved).unwrap(), edited);
    assert_eq!(fs::read_to_string(path).unwrap(), current);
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
    let tasks_tip = trail.git(&["rev-parse", "refs/trail/data"]);
    let index = fs::read_to_string(trail.dir.join(".git/trail/opindex")).unwrap();
    assert!(
        index
            .lines()
            .any(|line| line == format!("I {} {tasks_tip}", edited["id"].as_str().unwrap()))
    );
    assert!(
        index
            .lines()
            .any(|line| line == format!("I {identity} {tasks_tip}"))
    );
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
    let tip = trail.git(&["rev-parse", "refs/trail/data"]);

    let shown = trail.json(&["task", "show", other]);

    assert_eq!(shown["title"], "Second");
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), tip);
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
    let tip = trail.git(&["rev-parse", "refs/trail/data"]);
    for field in ["title", "status", "priority", "reporter", "assignee"] {
        let prefix = format!("{field}: ");
        let line = original
            .lines()
            .find(|line| line.starts_with(&prefix))
            .unwrap();
        let edited = original.replacen(&format!("{line}\n"), "", 1);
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
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), tip);
    }
}

#[test]
fn a_hand_edit_cannot_make_the_reserved_identity_the_reporter() {
    let (trail, key, path) = task_file("First");
    let original = fs::read_to_string(&path).unwrap();
    let edited = original.replace("reporter: Test User\n", "reporter: UNASSIGNED\n");
    assert_ne!(edited, original);
    fs::write(&path, edited).unwrap();

    let refused = trail.run(&["task", "show", &key]);

    assert_eq!(refused.code, 1);
    assert!(
        refused
            .stderr
            .starts_with("Error: Couldn't import an edit to a task file:"),
        "{}",
        refused.stderr
    );
    assert!(
        refused
            .stderr
            .contains("Caused by: The reserved `UNASSIGNED` identity can't be the reporter"),
        "{}",
        refused.stderr
    );
    assert_eq!(fs::read_to_string(path).unwrap(), original);
}

#[test]
fn a_hand_edit_and_a_command_both_refuse_an_unknown_identity_id() {
    let (trail, key, path) = task_file("First");
    let missing = "0".repeat(52);
    let original = fs::read_to_string(&path).unwrap();
    let tip = trail.git(&["rev-parse", "refs/trail/data"]);
    let edited = original.replace(
        "assignee: UNASSIGNED\n",
        &format!("assignee: \"{missing}\"\n"),
    );
    assert_ne!(edited, original);
    let command = trail.run(&["task", "update", &key, "--assignee", &missing]);
    assert_eq!(command.code, 1, "{}", command.stderr);
    fs::write(&path, &edited).unwrap();

    let file = trail.run(&["task", "show", &key]);

    assert_eq!(file.code, 1, "{}", file.stdout);
    assert!(file.stderr.contains(&missing), "{}", file.stderr);
    let [saved] = crate::rejection::saved_copies(&trail).try_into().unwrap();
    assert_eq!(fs::read_to_string(saved).unwrap(), edited);
    assert_eq!(fs::read_to_string(path).unwrap(), original);
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), tip);
}

#[test]
fn a_hand_edit_refuses_an_unknown_relation_peer_id() {
    let (trail, key, path) = task_file("First");
    let missing = "a".repeat(51) + "0";
    let original = fs::read_to_string(&path).unwrap();
    let tip = trail.git(&["rev-parse", "refs/trail/data"]);
    let edited = original.replace(
        "title: First\n",
        &format!("title: First\nrelated: [{missing}]\n"),
    );
    assert_ne!(edited, original);
    fs::write(&path, &edited).unwrap();

    let refused = trail.run(&["task", "show", &key]);

    assert_eq!(refused.code, 1, "{}", refused.stdout);
    assert!(refused.stderr.contains(&missing), "{}", refused.stderr);
    assert_eq!(fs::read_to_string(path).unwrap(), original);
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), tip);
}

#[test]
fn a_hand_edit_can_set_the_assignee_to_unassigned() {
    let (trail, key, path) = task_file("First");
    trail.ok(&["task", "pickup", &key]);
    let original = fs::read_to_string(&path).unwrap();
    let edited = original.replace("assignee: Test User\n", "assignee: UNASSIGNED\n");
    assert_ne!(edited, original);
    fs::write(&path, edited).unwrap();

    let shown = trail.json(&["task", "show", &key]);
    assert_eq!(
        shown["assignee"]["id"],
        trail_schema::UNASSIGNED.to_string()
    );
    let changes = trail.json(&["task", "history", &key]);
    let last = changes.as_array().unwrap().last().unwrap();
    assert_eq!(last["source"], "manual_edit");
    assert_eq!(last["op"], "set_field");
    assert_eq!(last["set"]["assignee"], shown["assignee"]);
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
    let invalid = original.replace("name: App\n", "");
    fs::write(&path, &invalid).unwrap();

    let refused = trail.run(&["project", "show", "APP"]);
    assert_eq!(refused.code, 1, "{}", refused.stdout);
    assert!(
        refused.stderr.contains("This field can't be unset"),
        "{}",
        refused.stderr
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), original);

    let cleared = original.replace("description: Description\n", "");
    fs::write(&path, cleared).unwrap();
    let shown = trail.json(&["project", "show", "APP"]);
    assert_eq!(shown["name"], "App");
    assert_eq!(shown.get("description"), None);
    assert!(!fs::read_to_string(path).unwrap().contains("description:"));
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
fn stored_legacy_keys_and_identity_aliases_resolve_on_a_task_file_edit() {
    let (trail, key, path) = task_file("Migrated task");
    let task = trail.json(&["task", "show", &key]);
    let task_id = task["id"].as_str().unwrap().parse().unwrap();
    let reporter: EntityId = task["reporter"]["id"].as_str().unwrap().parse().unwrap();
    let update = |ty, entity, field, value| {
        Operation::new(
            ty,
            OpKind::SetField,
            Subject::Change(entity),
            Origin::Command {
                nonce: Nonce::generate().unwrap(),
                author: Author::Identity(reporter),
            },
            OperationData {
                lamport: 2_u64.try_into().unwrap(),
                resolves: Default::default(),
                ts: 1_u64.try_into().unwrap(),
                payload: trail_payload::encode_set_field(field, value).unwrap(),
            },
        )
        .unwrap()
        .encode()
        .unwrap()
    };
    append_records(
        || trail.backend(),
        &[update(
            EntityType::Task,
            task_id,
            fields::LEGACY_KEYS,
            Value::Array(vec![
                Value::String("APP-12".into()),
                Value::String("APP-nxad".into()),
            ]),
        )],
    );
    append_records(
        || trail.backend(),
        &[update(
            EntityType::Identity,
            reporter,
            fields::ALIASES,
            Value::Array(vec![Value::String("Legacy author".into())]),
        )],
    );
    for legacy_key in ["APP-12", "APP-nxad"] {
        assert_eq!(trail.json(&["task", "show", legacy_key])["id"], task["id"]);
    }
    trail.ok(&["task", "update", &key, "--priority", "HIGH"]);
    let edited = fs::read_to_string(&path)
        .unwrap()
        .replace("assignee: UNASSIGNED\n", "assignee: Legacy author\n");
    fs::write(&path, edited).unwrap();

    let shown = trail.json(&["task", "show", "APP-12"]);

    assert_eq!(shown["assignee"], task["reporter"]);
    let restored = fs::read_to_string(path).unwrap();
    assert!(restored.contains("legacy_keys: [\"APP-12\",\"APP-nxad\"]\n"));
    assert!(!restored.contains("assignee: Legacy author\n"));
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

/// Two creations like `created` whose IDs start with the same four symbols,
/// which is all that a display key shows of an ID that no other starts like.
fn colliding(created: &Record) -> [Record; 2] {
    let text = std::str::from_utf8(created.as_bytes()).unwrap();
    let operation: serde_json::Value = serde_json::from_str(text).unwrap();
    let nonce = operation["nonce"].as_str().unwrap();
    let mut seen = HashMap::new();
    loop {
        let reissued = text.replace(nonce, &Nonce::generate().unwrap().to_string());
        let candidate = Record::parse(reissued.as_bytes()).unwrap();
        let prefix = candidate.id().to_string()[..4].to_owned();
        if let Some(other) = seen.insert(prefix, candidate.clone()) {
            return [other, candidate];
        }
    }
}

#[test]
fn a_task_file_that_cites_a_task_whose_key_grew_is_written_again() {
    let (trail, key, _) = task_file("Template");
    let template = trail.json(&["task", "show", &key]);
    let template = template["id"].as_str().unwrap().parse().unwrap();
    let store = trail_store::Store::open(trail.backend()).unwrap();
    let tasks = store.snapshot().unwrap();
    let [peer, twin] = colliding(
        &tasks
            .log(EntityType::Task, template)
            .unwrap()
            .unwrap()
            .records[0],
    );
    append_records(|| trail.backend(), std::slice::from_ref(&peer));
    let peer = peer.entity().to_string();
    let short = trail.json(&["task", "show", &peer])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let citing = trail.json(&["task", "create", "-p", "APP", "-t", "Citing"]);
    let citing = citing["key"].as_str().unwrap();
    let citing_path = trail.dir.join(format!(".trail/tasks/APP/{citing}.md"));
    let edited = fs::read_to_string(&citing_path).unwrap().replace(
        "title: Citing\n",
        &format!("title: Citing\ndepends_on: [{short}]\n"),
    );
    fs::write(&citing_path, edited).unwrap();
    trail.ok(&["task", "show", citing]);
    assert!(
        fs::read_to_string(&citing_path).unwrap().contains(&short),
        "the citation was imported"
    );

    append_records(|| trail.backend(), &[twin]);
    trail.ok(&["project", "create", "OPS", "--name", "Operations"]);

    let long = trail.json(&["task", "show", &peer])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        long.starts_with(&short) && long.len() > short.len(),
        "{long}"
    );
    let written = fs::read_to_string(&citing_path).unwrap();
    assert!(written.contains(&format!("{long}\n")), "{written}");
    let directory = citing_path.parent().unwrap();
    assert!(directory.join(format!("{long}.md")).exists());
    assert!(!directory.join(format!("{short}.md")).exists());
}

#[test]
fn a_rejected_edit_of_a_file_whose_key_grew_says_where_the_task_file_is_now() {
    let (trail, key, _) = task_file("Template");
    let template = trail.json(&["task", "show", &key]);
    let template = template["id"].as_str().unwrap().parse().unwrap();
    let store = trail_store::Store::open(trail.backend()).unwrap();
    let tasks = store.snapshot().unwrap();
    let [first, twin] = colliding(
        &tasks
            .log(EntityType::Task, template)
            .unwrap()
            .unwrap()
            .records[0],
    );
    append_records(|| trail.backend(), std::slice::from_ref(&first));
    trail.ok(&["project", "create", "OPS", "--name", "Operations"]);
    let first = first.entity().to_string();
    let short = trail.json(&["task", "show", &first])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let directory = trail.dir.join(".trail/tasks/APP");
    let old = directory.join(format!("{short}.md"));
    append_records(|| trail.backend(), &[twin]);
    fs::write(&old, "not a task file\n").unwrap();

    let run = trail.run(&["task", "list"]);

    assert_eq!(run.code, 1, "{}", run.stdout);
    let long = trail.json(&["task", "show", &first])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let new = directory.join(format!("{long}.md"));
    assert!(new.exists() && !old.exists());
    assert!(
        run.stderr.contains(&format!(
            "Hint: The stored values are now in the task file {}. Your edited file is saved in ",
            new.canonicalize().unwrap().display()
        )),
        "{}",
        run.stderr
    );
}
