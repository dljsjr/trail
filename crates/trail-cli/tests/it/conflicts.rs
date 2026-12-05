use serde_json::json;
use trail_id::{EntityId, OpId};
use trail_nonce::Nonce;
use trail_op::{
    Author, CanonicalObject, EntityType, OpKind, Operation, OperationData, Origin, Record, Subject,
};
use trail_testkit::append_records;

use crate::Trail;

struct Item {
    key: String,
    id: EntityId,
    author: EntityId,
}

impl Item {
    fn new(trail: &Trail, title: &str) -> Self {
        let created = trail.json(&["task", "create", "-p", "APP", "-t", title]);
        Self {
            key: created["key"].as_str().unwrap().to_owned(),
            id: created["id"].as_str().unwrap().parse().unwrap(),
            author: created["reporter"]["id"].as_str().unwrap().parse().unwrap(),
        }
    }

    fn record(&self, kind: OpKind, lamport: u64, payload: &str, resolves: Vec<OpId>) -> Record {
        let merge = kind == OpKind::Conflict;
        Operation::new(
            EntityType::Task,
            kind,
            Subject::Change(self.id),
            if merge {
                Origin::Merge
            } else {
                Origin::Command {
                    nonce: Nonce::generate().unwrap(),
                    author: Author::Identity(self.author),
                }
            },
            OperationData {
                lamport: (lamport).try_into().unwrap(),
                resolves: resolves.into_iter().collect(),
                ts: 1_796_000_000_000_u64.try_into().unwrap(),
                payload: CanonicalObject::from_bytes(payload.as_bytes()).unwrap(),
            },
        )
        .unwrap()
        .encode()
        .unwrap()
    }

    fn conflict(&self, part: &str, parents: &[&Record]) -> Record {
        self.conflict_from(part, parents, self.id.to_string().parse().unwrap())
    }

    fn conflict_from(&self, part: &str, parents: &[&Record], base: OpId) -> Record {
        let lamport = 1 + parents.iter().map(|record| record.lamport()).max().unwrap();
        let mut ids: Vec<_> = parents.iter().map(|record| record.id()).collect();
        ids.sort();
        let parents = ids
            .iter()
            .map(|id| format!(r#""{id}""#))
            .collect::<Vec<_>>()
            .join(",");
        self.record(
            OpKind::Conflict, lamport,
            &format!(r#"{{"kind":"concurrent","metadata":{{"base":"{base}"}},"parents":[{parents}],"targets":[{{"entity":"{id}","part":"{part}"}}]}}"#, id=self.id),
            vec![],
        )
    }
}

fn repo() -> Trail {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    trail
}

fn refresh_task_files(trail: &Trail) {
    trail.ok(&["project", "create", "OPS", "--name", "Operations"]);
}

fn task_file(trail: &Trail, task: &Item) -> std::path::PathBuf {
    trail.dir.join(format!(".trail/tasks/APP/{}.md", task.key))
}

fn read_task_file(trail: &Trail, task: &Item) -> String {
    std::fs::read_to_string(task_file(trail, task)).unwrap()
}

fn priority_conflict(trail: &Trail) -> (Item, OpId) {
    let task = Item::new(trail, "Conflict example");
    let low = task.record(
        OpKind::SetField,
        2,
        r#"{"field":"priority","value":"LOW"}"#,
        vec![],
    );
    let high = task.record(
        OpKind::SetField,
        2,
        r#"{"field":"priority","value":"HIGH"}"#,
        vec![],
    );
    let conflict = task.conflict("field:priority", &[&low, &high]);
    let id = conflict.id();
    append_records(|| trail.backend(), &[low, high, conflict]);
    (task, id)
}

#[test]
fn show_and_history_use_the_same_storage_part_for_a_conflict() {
    let trail = repo();
    let (task, conflict) = priority_conflict(&trail);
    let id = conflict.to_string();

    let shown = trail.json(&["task", "show", &task.key]);
    let history = trail.json(&["task", "history", &task.key]);

    let shown = &shown["conflicts"][0];
    assert_eq!(shown["ids"], json!([id]));
    let history = history
        .as_array()
        .unwrap()
        .iter()
        .find(|change| change["id"] == id)
        .unwrap();
    assert_eq!(shown["part"], "field:priority");
    assert_eq!(history["conflict"]["targets"][0]["part"], shown["part"]);
}

#[test]
fn an_unset_conflict_side_is_empty_and_shows_first() {
    let trail = repo();
    let task = Item::new(&trail, "Conflict with no value");
    let base = task.record(
        OpKind::SetField,
        2,
        r#"{"field":"legacy_keys","value":["OLD-1"]}"#,
        vec![],
    );
    let unset = task.record(OpKind::UnsetField, 3, r#"{"field":"legacy_keys"}"#, vec![]);
    let set = task.record(
        OpKind::SetField,
        3,
        r#"{"field":"legacy_keys","value":["NEW-1"]}"#,
        vec![],
    );
    let conflict = task.conflict_from("field:legacy_keys", &[&unset, &set], base.id());
    append_records(|| trail.backend(), &[base, unset, set, conflict]);
    refresh_task_files(&trail);

    let shown = trail.json(&["task", "show", &task.key]);
    assert_eq!(shown["conflicts"][0]["base"], json!(["OLD-1"]));
    assert_eq!(
        shown["conflicts"][0]["sides"],
        json!([{}, {"value": ["NEW-1"]}])
    );
    assert!(read_task_file(&trail, &task).contains(concat!(
        "<<<<<<< conflict field legacy_keys: side 1 of 2\n",
        "||||||| base\n",
        "legacy_keys: [\"OLD-1\"]\n",
        "=======\n",
        "legacy_keys: [\"NEW-1\"]\n",
        ">>>>>>> conflict field legacy_keys: side 2 of 2\n",
    )));
}

#[test]
fn setting_a_part_names_all_its_open_conflicts_and_leaves_other_parts_open() {
    let trail = repo();
    let (task, first_id) = priority_conflict(&trail);
    let [one, two, three, four] = [
        (OpKind::SetField, r#"{"field":"priority","value":"HIGH"}"#),
        (OpKind::SetField, r#"{"field":"priority","value":"LOW"}"#),
        (OpKind::SetBody, r#"{"body":"First"}"#),
        (OpKind::SetBody, r#"{"body":"Second"}"#),
    ]
    .map(|(kind, payload)| task.record(kind, 3, payload, vec![]));
    let priority = task.conflict("field:priority", &[&one, &two]);
    let body = task.conflict("body", &[&three, &four]);
    let body_id = body.id().to_string();
    let mut resolved = [first_id, priority.id()];
    resolved.sort();
    append_records(|| trail.backend(), &[one, two, three, four, priority, body]);

    trail.ok(&["task", "update", &task.key, "--priority", "MEDIUM"]);
    let history = trail.json(&["task", "history", &task.key]);
    let last = history.as_array().unwrap().last().unwrap();
    assert_eq!(last["op"], "set_field");
    assert_eq!(last["resolves"], json!(resolved.map(|id| id.to_string())));
    let shown = trail.json(&["task", "show", &task.key]);
    assert_eq!(shown["conflicts"].as_array().unwrap().len(), 1);
    assert_eq!(shown["conflicts"][0]["part"], "body");
    assert_eq!(shown["conflicts"][0]["ids"], json!([body_id]));
}

#[test]
fn setting_the_projected_value_still_records_a_resolution() {
    let trail = repo();
    let (task, conflict) = priority_conflict(&trail);
    let current = trail.json(&["task", "show", &task.key]);
    let priority = current["priority"].as_str().unwrap();

    trail.ok(&["task", "update", &task.key, "--priority", priority]);
    let history = trail.json(&["task", "history", &task.key]);
    let last = history.as_array().unwrap().last().unwrap();
    assert_eq!(last["set"], json!({"priority":priority}));
    assert_eq!(last["resolves"], json!([conflict.to_string()]));
    assert_eq!(
        trail.json(&["task", "show", &task.key])["conflicts"],
        json!([])
    );
}

#[test]
fn an_unchanged_relation_set_does_not_skip_a_field_resolution() {
    let trail = repo();
    let (task, conflict) = priority_conflict(&trail);
    let current = trail.json(&["task", "show", &task.key]);
    let priority = current["priority"].as_str().unwrap();

    trail.ok(&[
        "task",
        "update",
        &task.key,
        "--priority",
        priority,
        "--related",
        "",
    ]);

    let history = trail.json(&["task", "history", &task.key]);
    let last = history.as_array().unwrap().last().unwrap();
    assert_eq!(last["set"], json!({"priority": priority}));
    assert_eq!(last["resolves"], json!([conflict.to_string()]));
    assert_eq!(
        trail.json(&["task", "show", &task.key])["conflicts"],
        json!([])
    );
}

#[test]
fn an_edit_of_a_plain_line_resolves_a_conflict_that_arrived_after_the_file_was_written() {
    let trail = repo();
    let (task, conflict) = priority_conflict(&trail);
    let contents = read_task_file(&trail, &task);
    assert!(contents.contains("priority: MEDIUM\n"));
    std::fs::write(
        task_file(&trail, &task),
        contents.replace("priority: MEDIUM\n", "priority: HIGH\n"),
    )
    .unwrap();

    let shown = trail.json(&["task", "show", &task.key]);
    assert_eq!(shown["priority"], "HIGH");
    assert_eq!(shown["conflicts"], json!([]));
    let history = trail.json(&["task", "history", &task.key]);
    let last = history.as_array().unwrap().last().unwrap();
    assert_eq!(last["source"], "manual_edit");
    assert_eq!(last["resolves"], json!([conflict.to_string()]));
    assert!(read_task_file(&trail, &task).contains("priority: HIGH\n"));
}

fn resolve_priority(task: &Item, id: OpId, value: &str) -> Record {
    task.record(
        OpKind::SetField,
        4,
        &format!(r#"{{"field":"priority","value":"{value}"}}"#),
        vec![id],
    )
}

fn records(trail: &Trail, ty: EntityType, id: EntityId) -> Vec<Record> {
    let store = trail_store::Store::open(trail.backend()).unwrap();
    let snapshot = store.snapshot().unwrap();
    snapshot.log(ty, id).unwrap().unwrap().records
}

fn replace_block(text: &str, label: &str, plain: &str) -> String {
    let (before, rest) = text
        .split_once(&format!("<<<<<<< conflict {label}"))
        .unwrap();
    let (_, end) = rest.split_once("\n>>>>>>>").unwrap();
    let (_, after) = end.split_once('\n').unwrap();
    format!("{before}{plain}{after}")
}

#[test]
fn replacing_a_field_block_with_the_projected_value_imports_one_resolving_write() {
    let trail = repo();
    let (task, id) = priority_conflict(&trail);
    refresh_task_files(&trail);
    let before = trail.json(&["task", "show", &task.key]);
    let selected = before["priority"].as_str().unwrap();
    let edited = replace_block(
        &read_task_file(&trail, &task),
        "field priority",
        &format!("priority: {selected}\n"),
    );
    std::fs::write(task_file(&trail, &task), edited).unwrap();

    let shown = trail.json(&["task", "show", &task.key]);
    assert_eq!(shown["priority"], selected);
    assert_eq!(shown["conflicts"], json!([]));
    let history = trail.json(&["task", "history", &task.key]);
    let records = history.as_array().unwrap();
    assert_eq!(records.len(), 5);
    assert_eq!(records[4]["source"], "manual_edit");
    assert_eq!(records[4]["set"], json!({"priority":selected}));
    assert_eq!(records[4]["resolves"], json!([id.to_string()]));
    assert!(!read_task_file(&trail, &task).contains("<<<<<<<"));
}

#[test]
fn replacing_a_stale_block_with_the_already_resolved_value_imports_nothing() {
    let trail = repo();
    let (task, id) = priority_conflict(&trail);
    refresh_task_files(&trail);
    append_records(|| trail.backend(), &[resolve_priority(&task, id, "LOW")]);
    let edited = replace_block(
        &read_task_file(&trail, &task),
        "field priority",
        "priority: LOW\n",
    );
    std::fs::write(task_file(&trail, &task), edited).unwrap();

    let shown = trail.json(&["task", "show", &task.key]);
    assert_eq!(shown["priority"], "LOW");
    assert_eq!(shown["conflicts"], json!([]));
    let history = trail.json(&["task", "history", &task.key]);
    assert_eq!(history.as_array().unwrap().len(), 5);
    assert_eq!(history[4]["op"], "set_field");
}

#[test]
fn replacing_a_body_block_with_empty_text_imports_one_resolving_write() {
    let trail = repo();
    let task = Item::new(&trail, "Body resolution");
    let [first, second] = [r#"{"body":"First"}"#, r#"{"body":"Second"}"#]
        .map(|payload| task.record(OpKind::SetBody, 2, payload, vec![]));
    let conflict = task.conflict("body", &[&first, &second]);
    let id = conflict.id().to_string();
    append_records(|| trail.backend(), &[first, second, conflict]);
    refresh_task_files(&trail);
    let edited = replace_block(&read_task_file(&trail, &task), "body", "");
    std::fs::write(task_file(&trail, &task), edited).unwrap();

    let shown = trail.json(&["task", "show", &task.key]);
    assert_eq!(shown["body"], "");
    assert_eq!(shown["conflicts"], json!([]));
    let history = trail.json(&["task", "history", &task.key]);
    assert_eq!(history.as_array().unwrap().len(), 5);
    assert_eq!(history[4]["source"], "manual_edit");
    assert_eq!(history[4]["set"], json!({"body":""}));
    assert_eq!(history[4]["resolves"], json!([id]));
}

#[test]
fn replacing_status_uses_the_projected_resolution_even_when_it_has_a_block() {
    let trail = repo();
    let task = Item::new(&trail, "Choose a status");
    let [ongoing, closed, done, wontfix] = [
        r#"{"field":"status","value":"IN PROGRESS"}"#,
        r#"{"field":"status","value":"COMPLETE"}"#,
        r#"{"field":"resolution","value":"DONE"}"#,
        r#"{"field":"resolution","value":"WONTFIX"}"#,
    ]
    .map(|payload| task.record(OpKind::SetField, 2, payload, vec![]));
    let status = task.conflict("field:status", &[&ongoing, &closed]);
    let resolution = task.conflict("field:resolution", &[&done, &wontfix]);
    append_records(
        || trail.backend(),
        &[ongoing, closed, done, wontfix, status, resolution],
    );
    refresh_task_files(&trail);
    let edited = replace_block(
        &read_task_file(&trail, &task),
        "field status",
        "status: COMPLETE\n",
    );
    std::fs::write(task_file(&trail, &task), edited).unwrap();

    let shown = trail.json(&["task", "show", &task.key]);
    assert_eq!(shown["status"], "COMPLETE");
    assert_eq!(shown["conflicts"].as_array().unwrap().len(), 1);
    assert_eq!(shown["conflicts"][0]["part"], "field:resolution");
}

#[test]
fn a_stale_choice_equal_to_the_tip_is_not_subject_to_write_rules() {
    let trail = repo();
    let task = Item::new(&trail, "Choose a status");
    let [ongoing, closed] = [
        r#"{"field":"status","value":"IN PROGRESS"}"#,
        r#"{"field":"status","value":"COMPLETE"}"#,
    ]
    .map(|payload| task.record(OpKind::SetField, 2, payload, vec![]));
    let conflict = task.conflict("field:status", &[&ongoing, &closed]);
    let id = conflict.id();
    append_records(|| trail.backend(), &[ongoing, closed, conflict]);
    refresh_task_files(&trail);
    let resolve = task.record(
        OpKind::SetField,
        4,
        r#"{"field":"status","value":"COMPLETE"}"#,
        vec![id],
    );
    let resolve_id = resolve.id();
    append_records(|| trail.backend(), &[resolve]);
    let edited = replace_block(
        &read_task_file(&trail, &task),
        "field status",
        "status: COMPLETE\n",
    );
    std::fs::write(task_file(&trail, &task), edited).unwrap();

    let shown = trail.json(&["task", "show", &task.key]);
    assert_eq!(shown["status"], "COMPLETE");
    let records = records(&trail, EntityType::Task, task.id);
    assert_eq!(records.len(), 5);
    assert_eq!(records[4].id(), resolve_id);
}

#[test]
fn reopening_by_hand_or_command_clears_a_conflicted_resolution() {
    let trail = repo();
    let hand = Item::new(&trail, "Same task title");
    let cli = Item::new(&trail, "Same task title");
    let ids = [&hand, &cli].map(|task| {
        trail.ok(&["task", "complete", &task.key, "--resolution", "DONE"]);
        let [done, wontfix] = [
            r#"{"field":"resolution","value":"DONE"}"#,
            r#"{"field":"resolution","value":"WONTFIX"}"#,
        ]
        .map(|payload| task.record(OpKind::SetField, 10, payload, vec![]));
        let conflict = task.conflict("field:resolution", &[&done, &wontfix]);
        let id = conflict.id().to_string();
        append_records(|| trail.backend(), &[done, wontfix, conflict]);
        id
    });
    refresh_task_files(&trail);
    trail.ok(&["task", "update", &cli.key, "--status", "IN PROGRESS"]);
    let prior = read_task_file(&trail, &hand);
    assert!(prior.contains("<<<<<<< conflict field resolution"));
    std::fs::write(
        task_file(&trail, &hand),
        prior.replace("status: COMPLETE", "status: IN PROGRESS"),
    )
    .unwrap();

    let comparable = |task: &Item| {
        let mut shown = trail.json(&["task", "show", &task.key]);
        for field in ["id", "key", "created_at", "updated_at"] {
            shown.as_object_mut().unwrap().remove(field);
        }
        shown
    };
    let hand_shown = comparable(&hand);
    assert_eq!(hand_shown, comparable(&cli));
    assert_eq!(hand_shown["status"], "IN PROGRESS");
    assert_eq!(hand_shown.get("resolution"), None);
    assert_eq!(hand_shown["conflicts"], json!([]));
    for (task, (id, source)) in [&hand, &cli]
        .into_iter()
        .zip(ids.into_iter().zip(["manual_edit", "command"]))
    {
        let history = trail.json(&["task", "history", &task.key]);
        let clear = history
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .take(2)
            .find(|edit| edit["unset"] == json!(["resolution"]))
            .unwrap();
        assert_eq!(clear["op"], "unset_field");
        assert_eq!(clear["resolves"], json!([id]));
        assert_eq!(clear["source"], source);
    }
}

#[test]
fn task_state_rules_apply_to_the_values_actually_imported() {
    let trail = repo();
    let task = Item::new(&trail, "Choose status and resolution");
    let file = task_file(&trail, &task);
    let show = ["task", "show", &task.key];
    let command = trail.run(&["task", "update", &task.key, "--status", "COMPLETE"]);
    assert_eq!(command.code, 1);
    let reason = "A completed task needs a resolution";
    assert!(command.stderr.contains(&format!("Error: {reason}")));
    let closed =
        read_task_file(&trail, &task).replace("status: NOT STARTED\n", "status: COMPLETE\n");
    std::fs::write(&file, &closed).unwrap();
    let refused = trail.run(&show);
    assert_eq!(refused.code, 1);
    assert!(refused.stderr.contains(&format!("Caused by: {reason}")));

    std::fs::write(
        &file,
        closed.replace("status: COMPLETE\n", "resolution: DONE\nstatus: COMPLETE\n"),
    )
    .unwrap();
    assert_eq!(trail.json(&show)["resolution"], "DONE");
    let unresolved = read_task_file(&trail, &task).replace("resolution: DONE\n", "");
    std::fs::write(&file, unresolved).unwrap();
    let refused = trail.run(&show);
    assert_eq!(refused.code, 1);
    assert!(refused.stderr.contains(&format!("Caused by: {reason}")));
    assert!(read_task_file(&trail, &task).contains("resolution: DONE\n"));
    let reopened = read_task_file(&trail, &task)
        .replace("status: COMPLETE\n", "status: IN PROGRESS\n")
        .replace("resolution: DONE\n", "resolution: WONTFIX\n");
    std::fs::write(&file, &reopened).unwrap();
    let refused = trail.run(&show);
    assert_eq!(refused.code, 1);
    assert!(refused.stderr.contains("resolution"));

    std::fs::write(&file, reopened.replace("resolution: WONTFIX\n", "")).unwrap();
    let shown = trail.json(&show);
    assert_eq!(shown["status"], "IN PROGRESS");
    assert_eq!(shown.get("resolution"), None);
}

#[test]
fn a_stale_replacement_that_differs_from_the_tip_is_still_a_write() {
    let trail = repo();
    let (task, id) = priority_conflict(&trail);
    refresh_task_files(&trail);
    append_records(|| trail.backend(), &[resolve_priority(&task, id, "LOW")]);
    let edited = replace_block(
        &read_task_file(&trail, &task),
        "field priority",
        "priority: HIGH\n",
    );
    std::fs::write(task_file(&trail, &task), edited).unwrap();

    let shown = trail.json(&["task", "show", &task.key]);
    assert_eq!(shown["priority"], "HIGH");
    let history = trail.json(&["task", "history", &task.key]);
    assert_eq!(history.as_array().unwrap().len(), 6);
    assert_eq!(history[5]["source"], "manual_edit");
    assert_eq!(history[5]["set"], json!({"priority":"HIGH"}));
    assert_eq!(history[5]["resolves"], json!([]));
}

#[test]
fn a_replacement_names_conflicts_that_are_open_at_the_tip_not_the_written_ones() {
    let trail = repo();
    let (task, old_id) = priority_conflict(&trail);
    refresh_task_files(&trail);
    let resolve = resolve_priority(&task, old_id, "LOW");
    let high = task.record(
        OpKind::SetField,
        5,
        r#"{"field":"priority","value":"HIGH"}"#,
        vec![],
    );
    let medium = task.record(
        OpKind::SetField,
        5,
        r#"{"field":"priority","value":"MEDIUM"}"#,
        vec![],
    );
    let new_conflict = task.conflict_from("field:priority", &[&high, &medium], resolve.id());
    let new_id = new_conflict.id().to_string();
    let chosen = if high.id() > medium.id() {
        "HIGH"
    } else {
        "MEDIUM"
    };
    append_records(|| trail.backend(), &[resolve, high, medium, new_conflict]);
    let edited = replace_block(
        &read_task_file(&trail, &task),
        "field priority",
        &format!("priority: {chosen}\n"),
    );
    std::fs::write(task_file(&trail, &task), edited).unwrap();

    let shown = trail.json(&["task", "show", &task.key]);
    assert_eq!(shown["conflicts"], json!([]));
    let history = trail.json(&["task", "history", &task.key]);
    let last = history.as_array().unwrap().last().unwrap();
    assert_eq!(last["set"], json!({"priority":chosen}));
    assert_eq!(last["resolves"], json!([new_id]));
}

#[test]
fn a_deleted_line_and_an_emptied_body_in_a_second_worktree_survive_conflicts_at_the_tip() {
    let trail = repo();
    let created = trail.json(&[
        "task",
        "create",
        "-p",
        "APP",
        "-t",
        "Task",
        "--desc",
        "Original body",
    ]);
    let key = created["key"].as_str().unwrap();
    let path = format!(".trail/tasks/APP/{key}.md");
    let read_file = |dir: &std::path::Path| std::fs::read_to_string(dir.join(&path)).unwrap();
    let run = |dir: &std::path::Path, args: &[&str]| {
        let result = trail.run_in(dir, args);
        assert_eq!(result.code, 0, "{args:?}: {}", result.stderr);
        result.stdout
    };
    std::fs::write(
        trail.dir.join(&path),
        read_file(&trail.dir).replacen(
            "title: Task\n",
            "title: Task\nlegacy_keys: [\"TRAIL-12\"]\n",
            1,
        ),
    )
    .unwrap();
    trail.ok(&["task", "show", key]);
    let remote = trail.fixture.bare_repo("remote");
    trail.fixture.git(
        &trail.dir,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    trail.ok(&["sync", "--push"]);
    let linked = trail.fixture.git_worktree(&trail.dir, "linked");
    run(&linked, &["sync", "--push"]);
    let original = read_file(&linked);
    assert!(original.contains("legacy_keys: [\"TRAIL-12\"]\n"));
    assert!(original.ends_with("\n\nOriginal body\n"));

    trail.fixture.git(
        trail.fixture.root(),
        &["clone", "-q", remote.to_str().unwrap(), "other"],
    );
    let other = trail.fixture.root().join("other");
    run(&other, &["sync", "--push"]);
    for (dir, side, legacy_keys) in [
        (&trail.dir, "Alpha", "TRAIL-13"),
        (&other, "Beta", "TRAIL-14"),
    ] {
        let edited = read_file(dir)
            .replace(
                "legacy_keys: [\"TRAIL-12\"]\n",
                &format!("legacy_keys: [{legacy_keys}]\n"),
            )
            .replace("Original body", side);
        std::fs::write(dir.join(&path), edited).unwrap();
        run(dir, &["task", "show", key]);
    }
    trail.ok(&["sync", "--push"]);
    run(&other, &["sync", "--push"]);
    trail.ok(&["sync", "--push"]);
    let conflicts = trail.json(&["task", "show", key])["conflicts"].clone();
    assert_eq!(conflicts.as_array().unwrap().len(), 2);
    assert_eq!(read_file(&linked), original);

    let edited = original
        .replace("legacy_keys: [\"TRAIL-12\"]\n", "")
        .replace("\n\nOriginal body\n", "\n");
    std::fs::write(linked.join(&path), edited).unwrap();
    let shown: serde_json::Value =
        serde_json::from_str(&run(&linked, &["-f", "json", "task", "show", key])).unwrap();
    assert_eq!(shown["conflicts"], json!([]));
    assert_eq!(shown["body"], "");
    let history: serde_json::Value =
        serde_json::from_str(&run(&linked, &["-f", "json", "task", "history", key])).unwrap();
    let history = history.as_array().unwrap();
    let last_two = &history[history.len() - 2..];
    let cleared = last_two
        .iter()
        .find(|change| change["unset"] == json!(["legacy_keys"]))
        .unwrap();
    let emptied = last_two
        .iter()
        .find(|change| change["set"].get("body") == Some(&json!("")))
        .unwrap();
    assert_eq!(cleared["op"], "unset_field");
    for change in [cleared, emptied] {
        assert_eq!(change["source"], "manual_edit");
        assert_eq!(change["resolves"].as_array().unwrap().len(), 1);
    }
    assert!(!read_file(&linked).contains("<<<<<<<"));
}

#[test]
fn task_show_json_lists_the_open_conflict_and_its_values() {
    let trail = repo();
    let (task, id) = priority_conflict(&trail);
    let shown = trail.json(&["task", "show", &task.key]);

    assert_eq!(
        shown["conflicts"],
        json!([{
            "kind": "concurrent",
            "part": "field:priority",
            "ids": [id.to_string()],
            "base": "MEDIUM",
            "sides": [{"value": "HIGH"}, {"value": "LOW"}],
        }])
    );
}

#[test]
fn a_resolve_removes_the_conflict_from_both_show_formats() {
    let trail = repo();
    let (task, id) = priority_conflict(&trail);
    let resolve = resolve_priority(&task, id, "LOW");
    append_records(|| trail.backend(), &[resolve]);
    let shown = trail.json(&["task", "show", &task.key]);

    assert_eq!(shown["conflicts"], json!([]));
    assert_eq!(shown["priority"], "LOW");
    assert!(
        !trail
            .ok(&["task", "show", &task.key])
            .contains("Conflicts:")
    );
}

#[test]
fn task_show_text_lists_the_open_conflict_and_its_values() {
    let trail = repo();
    let (task, _) = priority_conflict(&trail);
    let shown = trail.ok(&["task", "show", &task.key]);

    assert!(
        shown.ends_with(
            "\n\nConflicts:\n  priority\n    Base: MEDIUM\n    Side 1: HIGH\n    Side 2: LOW\n"
        ),
        "{shown}"
    );
}

#[test]
fn body_conflicts_are_written_after_frontmatter_and_listed_in_show() {
    let trail = repo();
    let task = Item::new(&trail, "Body conflict");
    let [first, second, third] = [
        r#"{"body":"First"}"#,
        r#"{"body":"Second"}"#,
        r#"{"body":"Third\n"}"#,
    ]
    .map(|payload| task.record(OpKind::SetBody, 2, payload, vec![]));
    let conflict = task.conflict("body", &[&first, &second, &third]);
    append_records(|| trail.backend(), &[first, second, third, conflict]);
    refresh_task_files(&trail);

    let contents = read_task_file(&trail, &task);
    assert!(contents.ends_with("---\n\n<<<<<<< conflict body\n+++++++ side 1 of 3\nFirst\n------- base\n+++++++ side 2 of 3\nSecond\n+++++++ side 3 of 3\nThird\n\n>>>>>>> conflict body ends\n"), "{contents}");
    let shown = trail.json(&["task", "show", &task.key]);
    assert_eq!(shown["conflicts"][0]["base"], "");
    assert_eq!(
        shown["conflicts"][0]["sides"],
        json!([{"value": "First"}, {"value": "Second"}, {"value": "Third\n"}])
    );
    assert!(
        trail
            .ok(&["task", "show", &task.key])
            .contains("Conflicts:\n  Body\n")
    );
}

#[test]
fn a_hand_edit_inside_a_body_conflict_is_rejected_without_writing_a_change() {
    let trail = repo();
    let task = Item::new(&trail, "Body conflict");
    let [first, second] = [r#"{"body":"Body side one"}"#, r#"{"body":"Body side two"}"#]
        .map(|payload| task.record(OpKind::SetBody, 2, payload, vec![]));
    let conflict = task.conflict("body", &[&first, &second]);
    append_records(|| trail.backend(), &[first, second, conflict]);
    refresh_task_files(&trail);
    let path = trail.dir.join(format!(".trail/tasks/APP/{}.md", task.key));
    let written = read_task_file(&trail, &task);
    assert!(written.contains("<<<<<<< conflict body"));
    let edited = written.replace("\nBody side one\n", "\nChanged inside the block\n");
    assert_ne!(edited, written);
    std::fs::write(&path, &edited).unwrap();
    let before = trail.git(&["rev-parse", "refs/trail/data"]);

    let run = trail.run(&["task", "show", &task.key]);

    assert_eq!(run.code, 1, "{}", run.stdout);
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr
            .contains("A conflict block was added or edited without removing its markers")
    );
    let [saved] = crate::rejection::saved_copies(&trail).try_into().unwrap();
    assert_eq!(std::fs::read_to_string(saved).unwrap(), edited);
    assert_eq!(std::fs::read_to_string(path).unwrap(), written);
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);
}

#[test]
fn an_identity_conflict_shows_the_two_identity_labels() {
    let trail = repo();
    let task = Item::new(&trail, "Assignee conflict");
    trail.git(&["config", "user.name", "Second User"]);
    trail.git(&["config", "--unset", "trail.identity"]);
    trail.ok(&["project", "create", "AUX", "--name", "Auxiliary"]);
    let other = trail.git(&["config", "trail.identity"]);
    let known = task.author.to_string();
    let [first, second] = [known.as_str(), other.as_str()].map(|id| {
        task.record(
            OpKind::SetField,
            2,
            &format!(r#"{{"field":"assignee","value":"{id}"}}"#),
            vec![],
        )
    });
    let conflict = task.conflict("field:assignee", &[&first, &second]);
    append_records(|| trail.backend(), &[first, second, conflict]);
    refresh_task_files(&trail);

    let contents = read_task_file(&trail, &task);
    let text = trail.ok(&["task", "show", &task.key]);
    let (_, conflicts) = text.split_once("\n\nConflicts:\n").unwrap();
    for label in ["Test User", "Second User"] {
        assert!(
            contents.contains(&format!("assignee: {label}\n")),
            "{contents}"
        );
        assert!(conflicts.contains(&format!(": {label}\n")), "{text}");
    }
    let shown = trail.json(&["task", "show", &task.key]);
    let sides = shown["conflicts"][0]["sides"].as_array().unwrap();
    assert!(sides.contains(&json!({"value": {"id": known, "name": "Test User"}})));
    assert!(sides.contains(&json!({"value": {"id": other, "name": "Second User"}})));
}

#[test]
fn a_task_file_shows_the_conflict_instead_of_the_projected_field() {
    let trail = repo();
    let (task, _) = priority_conflict(&trail);
    refresh_task_files(&trail);
    let contents = read_task_file(&trail, &task);

    assert!(
        contents.contains(
            "\
<<<<<<< conflict field priority: side 1 of 2
priority: HIGH
||||||| base
priority: MEDIUM
=======
priority: LOW
>>>>>>> conflict field priority: side 2 of 2
"
        ),
        "{contents}"
    );
}
