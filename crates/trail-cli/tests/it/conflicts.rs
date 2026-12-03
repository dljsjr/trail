use serde_json::json;
use trail_id::{EntityId, OpId};
use trail_nonce::Nonce;
use trail_op::{CanonicalObject, EntityType, OpKind, Operation, Record, Source};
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
        Operation {
            entity_type: EntityType::Task,
            kind,
            entity: Some(self.id),
            lamport,
            resolves,
            nonce: (!merge).then(Nonce::generate),
            ts: 1_796_000_000_000,
            author: (!merge).then_some(self.author),
            source: if merge {
                Source::Merge
            } else {
                Source::Command
            },
            meta: None,
            payload: CanonicalObject::from_bytes(payload.as_bytes()).unwrap(),
        }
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
fn resolving_an_unknown_kind_checks_targets_not_the_kind_or_home_log_alone() {
    let trail = repo();
    let task = Item::new(&trail, "Unknown kind");
    let other = Item::new(&trail, "Other task");
    let note = |target: EntityId| {
        task.record(OpKind::Conflict, 2, &format!(r#"{{"kind":"future_kind","metadata":{{}},"parents":["{}"],"targets":[{{"entity":"{target}","part":"field:priority"}}]}}"#, task.id), vec![])
    };
    let local = note(task.id);
    let not_local = note(other.id);
    let resolve = local.id().to_string();
    let keep = not_local.id().to_string();
    append_records(|| trail.backend(), &[local, not_local]);

    trail.ok(&["task", "update", &task.key, "--priority", "LOW"]);
    let history = trail.json(&["task", "history", &task.key]);
    assert_eq!(
        history.as_array().unwrap().last().unwrap()["resolves"],
        json!([resolve])
    );
    assert_eq!(
        trail.json(&["task", "show", &task.key])["conflicts"],
        json!([])
    );
    assert_eq!(
        trail.json(&["task", "show", &other.key])["conflicts"],
        json!([{"kind":"future_kind", "id":keep}])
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
    task.record(OpKind::Resolve, 4, &format!(r#"{{"parents":[],"targets":[{{"entity":"{}","part":"field:priority"}}],"value":"{value}"}}"#, task.id), vec![id])
}

fn rule_note(ty: EntityType, home: EntityId, targets: &[EntityId]) -> Record {
    let mut targets: Vec<_> = targets
        .iter()
        .map(|entity| format!(r#"{{"entity":"{entity}","part":"body"}}"#))
        .collect();
    targets.sort();
    let payload = format!(
        r#"{{"kind":"rule","metadata":{{"rule":"some_rule"}},"parents":["{home}"],"targets":[{}]}}"#,
        targets.join(",")
    );
    Operation {
        entity_type: ty,
        kind: OpKind::Conflict,
        entity: Some(home),
        lamport: 2,
        resolves: vec![],
        nonce: None,
        ts: 1_796_000_000_000,
        author: None,
        source: Source::Merge,
        meta: None,
        payload: CanonicalObject::from_bytes(payload.as_bytes()).unwrap(),
    }
    .encode()
    .unwrap()
}

fn operation(record: &Record) -> &Operation {
    let trail_op::Form::Understood(operation) = record.form() else {
        panic!("Expected known change")
    };
    operation
}

fn note_targets(note: &Record) -> serde_json::Value {
    let payload: serde_json::Value =
        serde_json::from_slice(operation(note).payload.as_bytes()).unwrap();
    payload["targets"].clone()
}

fn records(trail: &Trail, ty: EntityType, id: EntityId) -> Vec<Record> {
    let store = trail_store::Store::open(trail.backend()).unwrap();
    let snapshot = store.snapshot(ty).unwrap();
    snapshot
        .log(&ty.as_str().parse().unwrap(), id)
        .unwrap()
        .unwrap()
        .records
}

fn remove_note(trail: &Trail, task: &Item, id: OpId) -> String {
    replace_block(
        &read_task_file(trail, task),
        &format!("rule some_rule {id}"),
        "",
    )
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
    assert_eq!(history[4]["op"], "resolve");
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
fn removing_a_note_from_target_files_resolves_once_in_its_home_log() {
    for also_remove_at_home in [false, true] {
        let trail = repo();
        let home = Item::new(&trail, "Conflict home");
        let peer = Item::new(&trail, "Conflict target");
        let note = rule_note(EntityType::Task, home.id, &[home.id, peer.id]);
        let id = note.id();
        let targets = note_targets(&note);
        append_records(|| trail.backend(), &[note]);
        refresh_task_files(&trail);
        for task in [Some(&peer), also_remove_at_home.then_some(&home)]
            .into_iter()
            .flatten()
        {
            std::fs::write(task_file(&trail, task), remove_note(&trail, task, id)).unwrap();
        }

        let shown = trail.json(&["task", "show", &peer.key]);
        assert_eq!(shown["conflicts"], json!([]));
        assert_eq!(
            trail.json(&["task", "show", &home.key])["conflicts"],
            json!([])
        );
        assert_eq!(records(&trail, EntityType::Task, peer.id).len(), 1);
        let home_records = records(&trail, EntityType::Task, home.id);
        assert_eq!(home_records.len(), 3);
        let resolve = operation(&home_records[2]);
        assert_eq!(resolve.source, Source::ManualEdit);
        assert_eq!(resolve.kind, OpKind::Resolve);
        assert_eq!(resolve.resolves, [id]);
        let payload: serde_json::Value =
            serde_json::from_slice(resolve.payload.as_bytes()).unwrap();
        assert_eq!(payload, json!({"parents": [], "targets": targets}));
    }
}

#[test]
fn a_removed_note_waits_for_its_held_home_without_blocking_other_work() {
    let trail = repo();
    let home = Item::new(&trail, "Conflict home");
    let target = Item::new(&trail, "Conflict target");
    let other = Item::new(&trail, "Other task");
    let note = rule_note(EntityType::Task, home.id, &[target.id]);
    let id = note.id();
    append_records(|| trail.backend(), &[note]);
    refresh_task_files(&trail);
    let home_path = task_file(&trail, &home);
    let original_home = read_task_file(&trail, &home);
    std::fs::write(&home_path, "invalid page").unwrap();
    let edited =
        remove_note(&trail, &target, id).replace("title: Conflict target", "title: Waited title");
    std::fs::write(task_file(&trail, &target), &edited).unwrap();

    let run = trail.run(&["task", "update", &other.key, "--priority", "HIGH"]);

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(
        run.stderr.contains(&format!(
            "The conflict lives on `{}`, whose file has an edit Trail can't import",
            home.key
        )),
        "{}",
        run.stderr
    );
    assert_eq!(records(&trail, EntityType::Task, target.id).len(), 1);
    assert_eq!(records(&trail, EntityType::Task, home.id).len(), 2);
    assert_eq!(read_task_file(&trail, &target), edited);
    assert_eq!(read_task_file(&trail, &home), "invalid page");
    let held = trail.run(&["task", "show", &target.key]);
    assert_eq!(held.code, 1);
    assert!(
        held.stderr
            .contains(&format!("The conflict lives on `{}`", home.key)),
        "{}",
        held.stderr
    );

    std::fs::write(&home_path, original_home).unwrap();
    trail.ok(&["task", "update", &other.key, "--priority", "LOW"]);

    let shown = trail.json(&["task", "show", &target.key]);
    assert_eq!(shown["title"], "Waited title");
    assert_eq!(shown["conflicts"], json!([]));
    let home_records = records(&trail, EntityType::Task, home.id);
    assert_eq!(home_records.len(), 3);
    assert_eq!(operation(&home_records[2]).resolves, [id]);
}

#[test]
fn held_note_homes_propagate_before_any_edit_is_staged() {
    let trail = repo();
    let mut chain = [
        Item::new(&trail, "A"),
        Item::new(&trail, "B"),
        Item::new(&trail, "C"),
    ];
    chain.sort_by(|a, b| a.key.cmp(&b.key));
    let [first, second, broken] = chain;
    let outer = rule_note(EntityType::Task, second.id, &[first.id]);
    let inner = rule_note(EntityType::Task, broken.id, &[second.id]);
    let removed = [outer.id(), inner.id()];
    append_records(|| trail.backend(), &[outer]);
    append_records(|| trail.backend(), &[inner]);
    refresh_task_files(&trail);
    std::fs::write(
        task_file(&trail, &first),
        remove_note(&trail, &first, removed[0]),
    )
    .unwrap();
    std::fs::write(
        task_file(&trail, &second),
        remove_note(&trail, &second, removed[1]),
    )
    .unwrap();
    std::fs::write(task_file(&trail, &broken), "invalid page").unwrap();

    let run = trail.run(&["project", "create", "FREE", "--name", "Unrelated work"]);

    assert_eq!(run.code, 0, "{}", run.stderr);
    for home in [second, broken] {
        assert!(
            run.stderr
                .contains(&format!("The conflict lives on `{}`", home.key)),
            "{}",
            run.stderr
        );
        assert_eq!(records(&trail, EntityType::Task, home.id).len(), 2);
    }
}

#[test]
fn removing_a_note_already_closed_at_the_tip_does_not_write_another_resolve() {
    let trail = repo();
    let home = Item::new(&trail, "Conflict home");
    let peer = Item::new(&trail, "Conflict target");
    let note = rule_note(EntityType::Task, home.id, &[peer.id]);
    let id = note.id();
    let resolution = json!({"parents": [], "targets": note_targets(&note)});
    append_records(|| trail.backend(), &[note]);
    refresh_task_files(&trail);
    let resolve = home.record(OpKind::Resolve, 3, &resolution.to_string(), vec![id]);
    let resolve_id = resolve.id();
    append_records(|| trail.backend(), &[resolve]);
    std::fs::write(task_file(&trail, &peer), remove_note(&trail, &peer, id)).unwrap();

    assert_eq!(
        trail.json(&["task", "show", &peer.key])["conflicts"],
        json!([])
    );
    let home_records = records(&trail, EntityType::Task, home.id);
    assert_eq!(home_records.len(), 3);
    assert_eq!(home_records[2].id(), resolve_id);
}

#[test]
fn a_note_whose_home_has_newer_data_holds_the_whole_file() {
    let trail = repo();
    let home = Item::new(&trail, "Conflict home");
    let peer = Item::new(&trail, "Conflict target");
    let note = rule_note(EntityType::Task, home.id, &[peer.id]);
    let id = note.id();
    append_records(|| trail.backend(), &[note]);
    refresh_task_files(&trail);
    let future = home.record(OpKind::SetBody, 3, r#"{"body":"Future change"}"#, vec![]);
    let bytes = std::str::from_utf8(future.as_bytes())
        .unwrap()
        .replacen(r#""v":1"#, r#""v":2"#, 1);
    append_records(
        || trail.backend(),
        &[Record::parse(bytes.as_bytes()).unwrap()],
    );
    let edited =
        remove_note(&trail, &peer, id).replace("title: Conflict target", "title: Held title");
    std::fs::write(task_file(&trail, &peer), &edited).unwrap();

    let run = trail.run(&["task", "show", &peer.key]);
    assert_eq!(run.code, 1);
    assert!(
        run.stderr.contains(&format!(
            "Conflict {id} has changes from a newer version of Trail"
        )),
        "{}",
        run.stderr
    );
    assert!(run.stderr.contains("Hint: Update Trail."), "{}", run.stderr);
    let reopened = trail.run(&["task", "show", &peer.key]);
    assert_eq!(reopened.stderr, run.stderr);
    assert_eq!(read_task_file(&trail, &peer), edited);
    assert_eq!(records(&trail, EntityType::Task, peer.id).len(), 1);
    assert_eq!(records(&trail, EntityType::Task, home.id).len(), 3);
}

#[test]
fn closing_an_identity_note_also_works_when_the_writer_needs_a_new_identity() {
    let trail = repo();
    let task = Item::new(&trail, "Target of an identity note");
    let note = rule_note(EntityType::Identity, task.author, &[task.id]);
    let id = note.id();
    append_records(|| trail.backend(), &[note]);
    refresh_task_files(&trail);
    trail
        .fixture
        .git(&trail.dir, &["config", "--unset", "trail.identity"]);
    std::fs::write(task_file(&trail, &task), remove_note(&trail, &task, id)).unwrap();

    assert_eq!(
        trail.json(&["task", "show", &task.key])["conflicts"],
        json!([])
    );
    let identity_records = records(&trail, EntityType::Identity, task.author);
    assert_eq!(identity_records.len(), 3);
    let resolve = operation(&identity_records[2]);
    assert_eq!(resolve.kind, OpKind::Resolve);
    assert_ne!(resolve.author.unwrap(), task.author);
    assert_eq!(resolve.resolves, [id]);
}

#[test]
fn a_note_removal_and_field_choice_in_one_file_share_one_import_commit() {
    let trail = repo();
    let (task, part_id) = priority_conflict(&trail);
    let note = rule_note(EntityType::Task, task.id, &[task.id]);
    let note_id = note.id();
    append_records(|| trail.backend(), &[note]);
    refresh_task_files(&trail);
    let before = trail
        .fixture
        .git(&trail.dir, &["rev-parse", "refs/trail/tasks"]);
    let edited = replace_block(
        &remove_note(&trail, &task, note_id),
        "field priority",
        "priority: LOW\n",
    );
    std::fs::write(task_file(&trail, &task), edited).unwrap();

    let shown = trail.json(&["task", "show", &task.key]);
    assert_eq!(shown["priority"], "LOW");
    assert_eq!(shown["conflicts"], json!([]));
    assert_eq!(
        trail
            .fixture
            .git(&trail.dir, &["rev-parse", "refs/trail/tasks^"]),
        before
    );
    let records = records(&trail, EntityType::Task, task.id);
    let recent = &records[records.len() - 2..];
    let [set, resolve] = [operation(&recent[0]), operation(&recent[1])];
    assert_eq!(
        (set.kind.clone(), set.resolves.as_slice()),
        (OpKind::SetField, &[part_id][..])
    );
    assert_eq!(
        (resolve.kind.clone(), resolve.resolves.as_slice()),
        (OpKind::Resolve, &[note_id][..])
    );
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
    let resolve = task.record(OpKind::Resolve, 4, &format!(r#"{{"parents":[],"targets":[{{"entity":"{}","part":"field:status"}}],"value":"COMPLETE"}}"#, task.id), vec![id]);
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
    assert_eq!(hand_shown["resolution"], json!(null));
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
            .find(|edit| edit["set"].get("resolution") == Some(&serde_json::Value::Null))
            .unwrap();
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
    let reopened = read_task_file(&trail, &task)
        .replace("status: COMPLETE\n", "status: IN PROGRESS\n")
        .replace("resolution: DONE\n", "resolution: WONTFIX\n");
    std::fs::write(&file, &reopened).unwrap();
    let refused = trail.run(&show);
    assert_eq!(refused.code, 1);
    assert!(refused.stderr.contains("resolution"));

    std::fs::write(
        &file,
        reopened.replace("resolution: WONTFIX\n", "resolution: null\n"),
    )
    .unwrap();
    let shown = trail.json(&show);
    assert_eq!(shown["status"], "IN PROGRESS");
    assert_eq!(shown["resolution"], json!(null));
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
fn null_and_empty_edits_in_a_second_worktree_survive_conflicts_at_the_tip() {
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
        read_file(&trail.dir).replacen("title: Task\n", "title: Task\nmemo: Original\n", 1),
    )
    .unwrap();
    trail.ok(&["task", "show", key]);
    let remote = trail.fixture.bare_repo("remote");
    trail.fixture.git(
        &trail.dir,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    trail.ok(&["sync"]);
    let linked = trail.fixture.git_worktree(&trail.dir, "linked");
    run(&linked, &["sync"]);
    let original = read_file(&linked);
    assert!(original.contains("memo: Original\n"));
    assert!(original.ends_with("\n\nOriginal body\n"));

    trail.fixture.git(
        trail.fixture.root(),
        &["clone", "-q", remote.to_str().unwrap(), "other"],
    );
    let other = trail.fixture.root().join("other");
    run(&other, &["sync"]);
    for (dir, side) in [(&trail.dir, "Alpha"), (&other, "Beta")] {
        let edited = read_file(dir)
            .replace("memo: Original\n", &format!("memo: {side}\n"))
            .replace("Original body", side);
        std::fs::write(dir.join(&path), edited).unwrap();
        run(dir, &["task", "show", key]);
    }
    trail.ok(&["sync"]);
    run(&other, &["sync"]);
    trail.ok(&["sync"]);
    let conflicts = trail.json(&["task", "show", key])["conflicts"].clone();
    assert_eq!(conflicts.as_array().unwrap().len(), 2);
    assert_eq!(read_file(&linked), original);

    let edited = original
        .replace("memo: Original\n", "memo: null\n")
        .replace("\n\nOriginal body\n", "\n");
    std::fs::write(linked.join(&path), edited).unwrap();
    let shown: serde_json::Value =
        serde_json::from_str(&run(&linked, &["-f", "json", "task", "show", key])).unwrap();
    assert_eq!(shown["conflicts"], json!([]));
    assert_eq!(shown["body"], "");
    let history: serde_json::Value =
        serde_json::from_str(&run(&linked, &["-f", "json", "task", "history", key])).unwrap();
    let history = history.as_array().unwrap();
    for (field, value) in [("memo", json!(null)), ("body", json!(""))] {
        let change = history[history.len() - 2..]
            .iter()
            .find(|change| change["set"].get(field).is_some())
            .unwrap();
        assert_eq!(change["set"][field], value);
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
            "sides": ["HIGH", "LOW"],
        }])
    );
}

#[test]
fn a_resolve_removes_the_conflict_from_both_show_formats() {
    let trail = repo();
    let (task, id) = priority_conflict(&trail);
    let resolve = task.record(OpKind::Resolve, 4, &format!(r#"{{"parents":[],"targets":[{{"entity":"{}","part":"field:priority"}}],"value":"LOW"}}"#, task.id), vec![id]);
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
        json!(["First", "Second", "Third\n"])
    );
    assert!(
        trail
            .ok(&["task", "show", &task.key])
            .contains("Conflicts:\n  Body\n")
    );
}

#[test]
fn a_hand_edit_inside_a_body_conflict_is_held_without_writing_a_change() {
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
    let before = trail.git(&["rev-parse", "refs/trail/tasks"]);

    let run = trail.run(&["task", "show", &task.key]);

    assert_eq!(run.code, 1, "{}", run.stdout);
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr
            .contains(&format!("Can't read task `{}`", task.key))
    );
    assert!(
        run.stderr
            .contains("A conflict block was added or edited without removing its markers")
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), edited);
    assert_eq!(trail.git(&["rev-parse", "refs/trail/tasks"]), before);
}

#[test]
fn a_rule_note_in_a_task_log_is_written_in_the_target_project_file() {
    let trail = repo();
    let task = Item::new(&trail, "Task with a rule conflict");
    let project = trail.json(&["project", "show", "APP"]);
    let project_id = project["id"].as_str().unwrap();
    let mut targets = [
        format!(r#"{{"entity":"{project_id}","part":"field:name"}}"#),
        format!(r#"{{"entity":"{}","part":"field:title"}}"#, task.id),
    ];
    targets.sort();
    let note = task.record(OpKind::Conflict, 2, &format!(r#"{{"kind":"rule","metadata":{{"rule":"future_rule"}},"parents":["{}"],"targets":[{}]}}"#, task.id, targets.join(",")), vec![]);
    let id = note.id();
    append_records(|| trail.backend(), &[note]);
    refresh_task_files(&trail);

    let marker = format!("<<<<<<< conflict rule future_rule {id}");
    let project_contents =
        std::fs::read_to_string(trail.dir.join(".trail/tasks/APP/PROJECT.md")).unwrap();
    assert!(project_contents.contains(&marker), "{project_contents}");
    assert!(read_task_file(&trail, &task).contains(&marker));
    assert_eq!(
        trail.json(&["task", "show", &task.key])["conflicts"],
        json!([{"kind":"rule", "id":id.to_string(), "rule":"future_rule"}])
    );
    assert!(
        trail
            .ok(&["task", "show", &task.key])
            .contains(&format!("Rule `future_rule` ({id})"))
    );
}

#[test]
fn an_identity_conflict_shows_known_labels_and_the_full_id_of_a_missing_identity() {
    let trail = repo();
    let task = Item::new(&trail, "Assignee conflict");
    let missing = "0123456789abcdefghjkmnpqrstvwxyz0123456789abcdefghjg";
    let known = task.author.to_string();
    let [first, second] = [known.as_str(), missing].map(|id| {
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
    assert!(contents.contains("assignee: Test User\n"), "{contents}");
    assert!(
        contents.contains(&format!("assignee: {missing}\n")),
        "{contents}"
    );
    let shown = trail.json(&["task", "show", &task.key]);
    let sides = shown["conflicts"][0]["sides"].as_array().unwrap();
    assert!(sides.contains(&json!({"id": known, "name": "Test User"})));
    assert!(sides.contains(&json!({"id": missing, "name": null})));
}

#[test]
fn a_placement_conflict_uses_the_normal_project_and_parent_labels() {
    let trail = repo();
    let parent = Item::new(&trail, "Parent");
    let task = Item::new(&trail, "Task that moved");
    let project = trail.json(&["project", "show", "APP"]);
    let project = project["id"].as_str().unwrap();
    let bug = task.record(
        OpKind::Move,
        2,
        &format!(r#"{{"placement":{{"kind":"BUG","parent":null,"project":"{project}"}}}}"#),
        vec![],
    );
    let child = task.record(
        OpKind::Move,
        2,
        &format!(
            r#"{{"placement":{{"kind":"SUBTASK","parent":"{}","project":"{project}"}}}}"#,
            parent.id
        ),
        vec![],
    );
    let conflict = task.conflict("placement", &[&bug, &child]);
    let placement_conflict = conflict.id();
    append_records(|| trail.backend(), &[bug, child, conflict]);
    refresh_task_files(&trail);

    let contents = read_task_file(&trail, &task);
    assert!(
        contents.contains(&format!(
            "project: APP\nkind: SUBTASK\nparent: {}\n",
            parent.key
        )),
        "{contents}"
    );
    assert!(contents.contains("project: APP\nkind: BUG\n"), "{contents}");
    assert!(
        contents.contains("||||||| base\nproject: APP\nkind: TASK\n"),
        "{contents}"
    );
    assert_eq!(
        trail.json(&["task", "show", &task.key])["conflicts"][0]["sides"],
        json!([
            {"project":"APP", "kind":"BUG", "parent":null},
            {"project":"APP", "kind":"SUBTASK", "parent":parent.key},
        ])
    );

    let field = |value| {
        task.record(
            OpKind::SetField,
            4,
            &format!(r#"{{"field":"placement","value":"{value}"}}"#),
            vec![],
        )
    };
    let first = field("first");
    let second = field("second");
    let conflict = task.conflict("field:placement", &[&first, &second]);
    let field_conflict = conflict.id();
    append_records(|| trail.backend(), &[first, second, conflict]);
    let shown = trail.json(&["task", "show", &task.key]);
    let history = trail.json(&["task", "history", &task.key]);
    for (id, part) in [
        (placement_conflict, "placement"),
        (field_conflict, "field:placement"),
    ] {
        let id = id.to_string();
        let shown = shown["conflicts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|conflict| conflict["ids"] == json!([id]))
            .unwrap();
        let written = history
            .as_array()
            .unwrap()
            .iter()
            .find(|change| change["id"] == id)
            .unwrap();
        assert_eq!(shown["part"], part);
        assert_eq!(written["conflict"]["targets"][0]["part"], shown["part"]);
    }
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
