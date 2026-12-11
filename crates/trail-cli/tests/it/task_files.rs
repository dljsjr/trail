use std::{collections::HashMap, fs, io::Write, path::Path, sync::mpsc, time::Duration};

use trail_id::EntityId;
use trail_jcs::Value;
use trail_nonce::Nonce;
use trail_op::{Author, EntityType, OpKind, Operation, OperationData, Origin, Record, Subject};
use trail_schema::fields;
use trail_testkit::append_records;

use crate::{Run, Trail, md::editor};

mod rule_notes;

fn new_task(title: &str) -> (Trail, String) {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let key = trail.json(&["task", "create", "-p", "APP", "-t", title])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    (trail, key)
}

pub(super) fn edit_to(trail: &Trail, key: &str, bytes: &str) -> Run {
    let mut input = tempfile::NamedTempFile::new_in(trail.fixture.root()).unwrap();
    input.write_all(bytes.as_bytes()).unwrap();
    let mut command = editor(trail, key, r#"cat "$REPLACEMENT" >"$1""#);
    command.env("REPLACEMENT", input.path());
    Run::of(command)
}

pub(super) fn saved_draft(run: &Run) -> &Path {
    let path = run
        .stderr
        .lines()
        .find_map(|line| {
            line.strip_prefix("Hint: ")
                .unwrap_or(line)
                .strip_prefix("Find the draft at ")?
                .strip_suffix('.')
        })
        .unwrap_or_else(|| panic!("No retained draft path in {}", run.stderr));
    Path::new(path)
}

#[test]
fn a_draft_edit_without_a_local_identity_creates_its_author() {
    let (trail, key) = new_task("Task");
    let old_identity = trail.git(&["config", "trail.identity"]);
    trail.git(&["config", "--unset", "trail.identity"]);
    let original = trail.ok(&["md", "show", &key]);
    let run = edit_to(
        &trail,
        &key,
        &original.replace("title: Task", "title: Edited"),
    );
    assert_eq!(run.code, 0, "{}", run.stderr);

    let history = trail.json(&["task", "history", &key]);

    let identity = trail.git(&["config", "trail.identity"]);
    assert_ne!(identity, old_identity);
    let edited = &history[1];
    assert_eq!(edited["author"]["id"], identity);
    assert_eq!(edited["source"], "manual_edit");
}

#[test]
fn a_semantically_unchanged_draft_does_not_need_an_author() {
    let (trail, key) = new_task("Task");
    let missing_author = "0".repeat(52);
    trail.git(&["config", "trail.identity", &missing_author]);
    let tip = trail.git(&["rev-parse", "refs/trail/data"]);
    let original = trail.ok(&["md", "show", &key]);

    let run = edit_to(
        &trail,
        &key,
        &original.replace("title: Task", "title: \"Task\""),
    );

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), tip);
}

#[test]
fn a_current_read_does_not_wait_for_the_write_lock() {
    let (trail, key) = new_task("First");
    trail.ok(&["task", "show", &key]);
    let run = run_while_write_locked(&trail, || trail.run(&["task", "show", &key]));

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(run.stderr, "");
    assert!(run.stdout.contains("First"));
}

#[test]
fn markdown_reads_use_the_current_cache_without_opening_task_histories() {
    let (trail, key) = new_task("Cached Markdown");
    trail.ok(&["task", "show", &key]);
    let original = trail.ok(&["md", "show", &key]);
    let tree = trail.git(&["rev-parse", "refs/trail/data:task"]);
    let _hidden = crate::cache_refresh::HiddenObject::by_id(&trail, &tree);

    assert_eq!(trail.ok(&["md", "show", &key]), original);
    trail.ok(&["md", "export", "exported"]);

    assert_eq!(
        fs::read_to_string(trail.dir.join("exported").join(format!("{key}.md"))).unwrap(),
        original
    );
}

#[test]
fn invalid_editor_bytes_are_refused_without_waiting_for_the_writer_lock() {
    let (trail, key) = new_task("First");
    trail.ok(&["task", "show", &key]);
    let invalid = b"\xff invalid UTF-8";
    let run = run_while_write_locked(&trail, || {
        let mut input = tempfile::NamedTempFile::new_in(trail.fixture.root()).unwrap();
        input.write_all(invalid).unwrap();
        let mut command = editor(&trail, &key, r#"cat "$REPLACEMENT" >"$1""#);
        command.env("REPLACEMENT", input.path());
        Run::of(command)
    });
    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(
        run.stderr
            .contains("Caused by:\n1: The file isn't UTF-8 text\n"),
        "{}",
        run.stderr
    );
    assert_eq!(fs::read(saved_draft(&run)).unwrap(), invalid);
}

fn run_while_write_locked(trail: &Trail, run: impl FnOnce() -> Run + Send) -> Run {
    let guard = trail_lock::Lock::default()
        .acquire(&trail.dir.join(".git/trail/lock"), |_| {})
        .unwrap();
    std::thread::scope(|scope| {
        let (sent, received) = mpsc::channel();
        scope.spawn(move || sent.send(run()).unwrap());
        let result = received.recv_timeout(Duration::from_secs(10));
        drop(guard);
        result.expect("the command must not wait for the write lock")
    })
}

#[test]
fn editing_a_top_level_tasks_project_moves_it() {
    let (trail, key) = new_task("Moving");
    trail.ok(&["project", "create", "WEB", "--name", "Website"]);
    let original = trail.json(&["task", "show", &key]);
    let written = trail.ok(&["md", "show", &key]);
    let run = edit_to(
        &trail,
        &key,
        &written.replace("project: APP", "project: WEB"),
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    let id = original["id"].as_str().unwrap();
    let moved = trail.json(&["task", "show", id]);
    assert_eq!(moved["project"], "WEB");
    let history = trail.json(&["task", "history", id]);
    let last = history.as_array().unwrap().last().unwrap();
    assert_eq!(last["source"], "manual_edit");
    assert_eq!(last["op"], "move");
}

#[test]
fn another_spelling_of_the_same_location_does_not_write_a_move() {
    let (trail, parent) = new_task("Parent");
    let child = trail.json(&[
        "task", "create", "-p", "APP", "-t", "Child", "--parent", &parent,
    ]);
    let child = child["key"].as_str().unwrap();
    let parent_id = trail.json(&["task", "show", &parent]);
    let parent_id = parent_id["id"].as_str().unwrap();
    let project_id = trail.json(&["project", "show", "APP"]);
    let project_id = project_id["id"].as_str().unwrap();
    let written = trail.ok(&["md", "show", child]);
    let tip = trail.git(&["rev-parse", "refs/trail/data"]);
    for (before, after) in [
        ("project: APP".into(), format!("project: {project_id}")),
        (format!("parent: {parent}"), format!("parent: {parent_id}")),
    ] {
        let edited = written.replace(&before, &after);
        assert_ne!(edited, written);
        let run = edit_to(&trail, child, &edited);
        assert_eq!(run.code, 0, "{}", run.stderr);
        assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), tip);
    }
}

#[test]
fn editing_a_subtasks_parent_moves_it_and_removing_that_line_promotes_it() {
    let (trail, parent) = new_task("Parent");
    let other = trail.json(&["task", "create", "-p", "APP", "-t", "Other parent"]);
    let other = other["key"].as_str().unwrap();
    let child = trail.json(&[
        "task", "create", "-p", "APP", "-t", "Child", "--parent", &parent,
    ]);
    let child = child["key"].as_str().unwrap();
    let draft = trail.ok(&["md", "show", child]);

    let reparented = draft.replace(&format!("parent: {parent}"), &format!("parent: {other}"));
    let run = edit_to(&trail, child, &reparented);
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(trail.json(&["task", "show", child])["parent"], other);

    let promoted = trail
        .ok(&["md", "show", child])
        .replace(&format!("parent: {other}\n"), "");
    let run = edit_to(&trail, child, &promoted);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let shown = trail.json(&["task", "show", child]);
    assert_eq!(shown["project"], "APP");
    assert_eq!(shown["kind"], "TASK");
    assert!(shown.get("parent").is_none());
}

#[test]
fn a_subtasks_project_and_kind_are_read_only_in_markdown() {
    let (trail, parent) = new_task("Parent");
    trail.ok(&["project", "create", "WEB", "--name", "Website"]);
    let child = trail.json(&[
        "task", "create", "-p", "APP", "-t", "Child", "--parent", &parent,
    ]);
    let child = child["key"].as_str().unwrap();
    let draft = trail.ok(&["md", "show", child]);
    let tip = trail.git(&["rev-parse", "refs/trail/data"]);

    for (old, new, reason) in [
        ("project: APP", "project: WEB", "Can't change `project`"),
        ("kind: SUBTASK", "kind: BUG", "`kind` is set by Trail"),
    ] {
        let edited = draft.replace(old, new);
        let refused = edit_to(&trail, child, &edited);
        assert_eq!(refused.code, 1, "{}", refused.stderr);
        assert!(refused.stderr.contains(reason), "{}", refused.stderr);
        assert_eq!(fs::read_to_string(saved_draft(&refused)).unwrap(), edited);
    }
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), tip);
}

#[test]
fn a_hand_edit_can_complete_and_demote_a_parent_in_one_batch() {
    let (trail, parent) = new_task("Parent");
    let destination = trail.json(&["task", "create", "-p", "APP", "-t", "Destination"]);
    let destination = destination["key"].as_str().unwrap();
    let child = trail.json(&[
        "task", "create", "-p", "APP", "-t", "Child", "--parent", &parent,
    ]);
    let child = child["key"].as_str().unwrap();
    let draft = trail.ok(&["md", "show", &parent]);
    let tip = trail.git(&["rev-parse", "refs/trail/data"]);
    let edited = draft
        .replace("status: NOT STARTED", "status: COMPLETE\nresolution: DONE")
        .replace("kind: TASK", &format!("kind: TASK\nparent: {destination}"));

    let run = edit_to(&trail, &parent, &edited);

    assert_eq!(run.code, 0, "{}", run.stderr);
    let shown = trail.json(&["task", "show", &parent]);
    assert_eq!(shown["status"], "COMPLETE");
    assert_eq!(shown["parent"], destination);
    assert_eq!(trail.json(&["task", "show", child])["parent"], destination);
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data^"]), tip);
}

#[test]
fn a_hand_edit_cannot_unset_the_required_task_fields() {
    let (trail, key) = new_task("First");
    let original = trail.ok(&["md", "show", &key]);
    let tip = trail.git(&["rev-parse", "refs/trail/data"]);
    for field in ["title", "status", "priority", "reporter", "assignee"] {
        let prefix = format!("{field}: ");
        let line = original
            .lines()
            .find(|line| line.starts_with(&prefix))
            .unwrap();
        let edited = original.replacen(&format!("{line}\n"), "", 1);

        let refused = edit_to(&trail, &key, &edited);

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
        assert_eq!(trail.ok(&["md", "show", &key]), original);
        assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), tip);
    }
}

#[test]
fn a_hand_edit_cannot_make_the_reserved_identity_the_reporter() {
    let (trail, key) = new_task("First");
    let original = trail.ok(&["md", "show", &key]);
    let edited = original.replace("reporter: Test User\n", "reporter: UNASSIGNED\n");
    assert_ne!(edited, original);

    let refused = edit_to(&trail, &key, &edited);

    assert_eq!(refused.code, 1);
    assert!(
        refused
            .stderr
            .contains("Caused by: The reserved `UNASSIGNED` identity can't be the reporter"),
        "{}",
        refused.stderr
    );
    assert_eq!(trail.ok(&["md", "show", &key]), original);
}

#[test]
fn a_hand_edit_and_a_command_both_refuse_an_unknown_identity_id() {
    let (trail, key) = new_task("First");
    let missing = "0".repeat(52);
    let original = trail.ok(&["md", "show", &key]);
    let tip = trail.git(&["rev-parse", "refs/trail/data"]);
    let edited = original.replace(
        "assignee: UNASSIGNED\n",
        &format!("assignee: \"{missing}\"\n"),
    );
    assert_ne!(edited, original);
    let command = trail.run(&["task", "update", &key, "--assignee", &missing]);
    assert_eq!(command.code, 1, "{}", command.stderr);

    let file = edit_to(&trail, &key, &edited);

    assert_eq!(file.code, 1, "{}", file.stdout);
    assert!(file.stderr.contains(&missing), "{}", file.stderr);
    assert_eq!(fs::read_to_string(saved_draft(&file)).unwrap(), edited);
    assert_eq!(trail.ok(&["md", "show", &key]), original);
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), tip);
}

#[test]
fn a_hand_edit_refuses_an_unknown_relation_peer_id() {
    let (trail, key) = new_task("First");
    let missing = "a".repeat(51) + "0";
    let original = trail.ok(&["md", "show", &key]);
    let tip = trail.git(&["rev-parse", "refs/trail/data"]);
    let edited = original.replace(
        "title: First\n",
        &format!("title: First\nrelated: [{missing}]\n"),
    );
    assert_ne!(edited, original);

    let refused = edit_to(&trail, &key, &edited);

    assert_eq!(refused.code, 1, "{}", refused.stdout);
    assert!(refused.stderr.contains(&missing), "{}", refused.stderr);
    assert_eq!(trail.ok(&["md", "show", &key]), original);
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), tip);
}

#[test]
fn a_hand_edit_can_set_the_assignee_to_unassigned() {
    let (trail, key) = new_task("First");
    trail.ok(&["task", "pickup", &key]);
    let original = trail.ok(&["md", "show", &key]);
    let edited = original.replace("assignee: Test User\n", "assignee: UNASSIGNED\n");
    assert_ne!(edited, original);
    let run = edit_to(&trail, &key, &edited);
    assert_eq!(run.code, 0, "{}", run.stderr);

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
fn list_filters_a_task_after_an_explicit_edit() {
    let (trail, key) = new_task("First");
    let original = trail.ok(&["md", "show", &key]);
    let edited = original.replace("status: NOT STARTED", "status: IN PROGRESS");
    let run = edit_to(&trail, &key, &edited);
    assert_eq!(run.code, 0, "{}", run.stderr);

    let listed = trail.json(&["task", "list", "--status", "IN PROGRESS"]);

    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["key"], key);
    assert_eq!(listed[0]["status"], "IN PROGRESS");
}

#[test]
fn stored_legacy_keys_and_identity_aliases_resolve_in_a_draft() {
    let (trail, key) = new_task("Migrated task");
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
    let original = trail.ok(&["md", "show", &key]);
    let edited = original.replace("assignee: UNASSIGNED\n", "assignee: Legacy author\n");
    let run = edit_to(&trail, "APP-12", &edited);
    assert_eq!(run.code, 0, "{}", run.stderr);

    let shown = trail.json(&["task", "show", "APP-12"]);

    assert_eq!(shown["assignee"], task["reporter"]);
    let written = trail.ok(&["md", "show", &key]);
    assert!(written.contains("legacy_keys: [\"APP-12\",\"APP-nxad\"]\n"));
    assert!(!written.contains("assignee: Legacy author\n"));
}

#[test]
fn creating_a_task_in_a_subdirectory_uses_the_discovered_repository() {
    let (trail, _) = new_task("First");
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
    assert_eq!(trail.json(&["task", "show", key])["title"], "Rendered");
    assert!(!trail.dir.join(".trail").exists());
}

/// Two creations like `created` whose IDs start with the same four symbols.
pub(super) fn colliding(created: &Record) -> [Record; 2] {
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
fn markdown_uses_the_current_key_of_a_relation_peer() {
    let (trail, key) = new_task("Template");
    let template = trail.json(&["task", "show", &key]);
    let template = template["id"].as_str().unwrap().parse().unwrap();
    let store = trail_store::Store::open(trail.backend()).unwrap();
    let tasks = store.snapshot().unwrap();
    let log = tasks.log(EntityType::Task, template).unwrap().unwrap();
    let [peer, twin] = colliding(log.records().first());
    append_records(|| trail.backend(), std::slice::from_ref(&peer));
    let peer = peer.entity().to_string();
    let short = trail.json(&["task", "show", &peer])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let citing = trail.json(&[
        "task",
        "create",
        "-p",
        "APP",
        "-t",
        "Citing",
        "--depends-on",
        &short,
    ]);
    let citing = citing["id"].as_str().unwrap();
    assert!(trail.ok(&["md", "show", citing]).contains(&short));

    crate::conflicts::edit_markdown(&trail, citing, |draft| {
        assert!(draft.contains(&format!("  - {short}\n")));
        append_records(|| trail.backend(), &[twin]);
        draft.replace("title: Citing\n", "title: Edited citation\n")
    });

    let long = trail.json(&["task", "show", &peer])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        long.starts_with(&short) && long.len() > short.len(),
        "{long}"
    );
    let written = trail.ok(&["md", "show", citing]);
    assert!(written.contains("title: Edited citation\n"), "{written}");
    assert!(written.contains(&format!("  - {long}\n")), "{written}");
    assert!(!written.contains(&format!("  - {short}\n")), "{written}");
}

#[test]
fn every_markdown_task_field_is_shown() {
    let (trail, key) = new_task("First");
    trail.ok(&["task", "complete", &key, "--resolution", "WONTFIX"]);
    let original = trail.ok(&["md", "show", &key]);
    let edited = original.replacen("title: First\n", "title: First\nlegacy_keys: [APP-12]\n", 1);
    let run = edit_to(&trail, &key, &edited);
    assert_eq!(run.code, 0, "{}", run.stderr);

    let text = trail.ok(&["md", "show", &key]);

    for (field, _) in fields::forms(EntityType::Task) {
        assert!(
            text.lines()
                .any(|line| line.starts_with(&format!("{field}: "))),
            "`{field}` is missing from:\n{text}"
        );
    }
}

#[test]
fn markdown_lists_relation_peers_in_label_order() {
    let (trail, key) = new_task("First");
    trail.ok(&["project", "create", "ZED", "--name", "Zed"]);
    let (first, last) = loop {
        let first = trail.json(&["task", "create", "-p", "APP", "-t", "App peer"]);
        let last = trail.json(&["task", "create", "-p", "ZED", "-t", "Zed peer"]);
        if last["id"].as_str() < first["id"].as_str() {
            break (first, last);
        }
    };
    let first = first["key"].as_str().unwrap();
    let last = last["key"].as_str().unwrap();
    trail.ok(&[
        "task",
        "update",
        &key,
        "--blocked-by",
        &format!("{last},{first}"),
        "--related",
        first,
    ]);

    let text = trail.ok(&["md", "show", &key]);

    assert!(
        text.ends_with(&format!(
            "blocked_by:\n  - {first}\n  - {last}\nrelated:\n  - {first}\n---\n"
        )),
        "{text}"
    );
}
