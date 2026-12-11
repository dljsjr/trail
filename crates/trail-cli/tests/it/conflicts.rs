use std::{
    fs, io,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use serde_json::json;
use trail_id::{EntityId, OpId};
use trail_nonce::Nonce;
use trail_op::{
    Author, CanonicalObject, EntityType, OpKind, Operation, OperationData, Origin, Record, Subject,
};
use trail_testkit::append_records;

use crate::{Run, Trail, md::editor};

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

pub(super) fn show_markdown(trail: &Trail, key: &str) -> String {
    trail.ok(&["md", "show", key])
}

fn edit_draft_in(
    trail: &Trail,
    cwd: &Path,
    key: &str,
    edit: impl FnOnce(&str) -> String,
) -> (Run, PathBuf) {
    let exchange = tempfile::tempdir_in(trail.fixture.root()).unwrap();
    let mut command = editor(
        trail,
        key,
        r#"
        printf '%s' "$1" > "$EXCHANGE/draft.tmp"
        mv "$EXCHANGE/draft.tmp" "$EXCHANGE/draft"
        attempts=0
        while [ ! -e "$EXCHANGE/finished" ]; do
            [ "$attempts" -lt 400 ] || exit 1
            attempts=$((attempts + 1))
            sleep 0.05
        done
        "#,
    );
    command.current_dir(cwd).env("EXCHANGE", exchange.path());

    thread::scope(|scope| {
        let run = scope.spawn(move || Run::of(command));
        let ready = exchange.path().join("draft");
        let deadline = Instant::now() + Duration::from_secs(20);
        let path = loop {
            match fs::read_to_string(&ready) {
                Ok(path) => break PathBuf::from(path),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => panic!("Couldn't read editor draft path: {error}"),
            }
            if run.is_finished() {
                let run = run.join().unwrap();
                panic!(
                    "Editor didn't open a draft (exit {}): {}",
                    run.code, run.stderr
                );
            }
            assert!(
                Instant::now() < deadline,
                "Editor didn't open a draft in time"
            );
            thread::sleep(Duration::from_millis(10));
        };
        let draft = fs::read_to_string(&path).unwrap();
        fs::write(&path, edit(&draft)).unwrap();
        fs::write(exchange.path().join("finished"), []).unwrap();
        (run.join().unwrap(), path)
    })
}

fn edit_markdown_in(trail: &Trail, cwd: &Path, key: &str, edit: impl FnOnce(&str) -> String) {
    let (run, _) = edit_draft_in(trail, cwd, key, edit);
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(run.stderr, "");
    assert_eq!(run.stdout, "");
}

pub(super) fn edit_markdown(trail: &Trail, key: &str, edit: impl FnOnce(&str) -> String) {
    edit_markdown_in(trail, &trail.dir, key, edit);
}

fn data_tip(trail: &Trail) -> String {
    trail.git(&["rev-parse", "refs/trail/data"])
}

fn assert_refused_draft(trail: &Trail, key: &str, reason: &str, edit: impl FnOnce(&str) -> String) {
    let written = show_markdown(trail, key);
    let edited = edit(&written);
    assert_ne!(edited, written);
    let before = data_tip(trail);

    let (run, path) = edit_draft_in(trail, &trail.dir, key, |draft| {
        assert_eq!(draft, written);
        edited.clone()
    });

    assert_eq!(run.code, 1, "{}", run.stderr);
    assert_eq!(run.stdout, "");
    assert!(run.stderr.contains(reason), "{}", run.stderr);
    let recovery = format!("Hint: Find the draft at {}.", path.display());
    assert!(
        run.stderr.lines().any(|line| line == recovery),
        "{}",
        run.stderr
    );
    assert_eq!(fs::read(path).unwrap(), edited.as_bytes());
    assert_eq!(data_tip(trail), before);
    assert_eq!(show_markdown(trail, key), written);
}

fn priority_conflict(trail: &Trail) -> (Item, OpId) {
    let task = Item::new(trail, "Conflict example");
    let id = append_priority_conflict(trail, &task);
    (task, id)
}

fn append_priority_conflict(trail: &Trail, task: &Item) -> OpId {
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
    id
}

#[test]
fn search_matches_a_value_only_shown_in_a_conflict_block() {
    let trail = repo();
    let (task, _) = priority_conflict(&trail);
    let plain = trail.run(&["task", "list"]);
    assert_eq!(plain.code, 0);
    assert_eq!(plain.stderr, "");
    assert!(!plain.stdout.contains("MEDIUM"));

    let found = trail.run(&["task", "list", "-q", "MEDIUM"]);

    assert_eq!(found.code, 0);
    assert_eq!(found.stderr, "");
    assert_eq!(found.stdout, plain.stdout);
    assert!(found.stdout.contains(&task.key));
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

    let shown = trail.json(&["task", "show", &task.key]);
    assert_eq!(shown["conflicts"][0]["base"], json!(["OLD-1"]));
    assert_eq!(
        shown["conflicts"][0]["sides"],
        json!([{}, {"value": ["NEW-1"]}])
    );
    assert!(show_markdown(&trail, &task.key).contains(concat!(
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
fn an_edit_of_a_plain_line_resolves_a_conflict_that_arrived_while_the_editor_was_open() {
    let trail = repo();
    let task = Item::new(&trail, "Conflict example");
    let mut conflict = None;
    edit_markdown(&trail, &task.key, |draft| {
        assert!(draft.contains("priority: MEDIUM\n"), "{draft}");
        conflict = Some(append_priority_conflict(&trail, &task));
        draft.replace("priority: MEDIUM\n", "priority: HIGH\n")
    });
    let conflict = conflict.unwrap();

    let shown = trail.json(&["task", "show", &task.key]);
    assert_eq!(shown["priority"], "HIGH");
    assert_eq!(shown["conflicts"], json!([]));
    let history = trail.json(&["task", "history", &task.key]);
    let last = history.as_array().unwrap().last().unwrap();
    assert_eq!(last["source"], "manual_edit");
    assert_eq!(last["resolves"], json!([conflict.to_string()]));
    assert!(show_markdown(&trail, &task.key).contains("priority: HIGH\n"));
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
    snapshot
        .log(ty, id)
        .unwrap()
        .unwrap()
        .into_parts()
        .1
        .into_vec()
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
fn choosing_the_projected_value_in_a_draft_records_one_resolving_write() {
    let trail = repo();
    let (task, id) = priority_conflict(&trail);
    let before = trail.json(&["task", "show", &task.key]);
    let selected = before["priority"].as_str().unwrap();
    edit_markdown(&trail, &task.key, |draft| {
        replace_block(draft, "field priority", &format!("priority: {selected}\n"))
    });

    let shown = trail.json(&["task", "show", &task.key]);
    assert_eq!(shown["priority"], selected);
    assert_eq!(shown["conflicts"], json!([]));
    let history = trail.json(&["task", "history", &task.key]);
    let records = history.as_array().unwrap();
    assert_eq!(records.len(), 5);
    assert_eq!(records[4]["source"], "manual_edit");
    assert_eq!(records[4]["set"], json!({"priority":selected}));
    assert_eq!(records[4]["resolves"], json!([id.to_string()]));
    assert!(!show_markdown(&trail, &task.key).contains("<<<<<<<"));
}

#[test]
fn choosing_the_already_resolved_value_in_a_stale_draft_makes_no_commit() {
    let trail = repo();
    let (task, id) = priority_conflict(&trail);
    let mut resolved_tip = None;
    edit_markdown(&trail, &task.key, |draft| {
        append_records(|| trail.backend(), &[resolve_priority(&task, id, "LOW")]);
        resolved_tip = Some(data_tip(&trail));
        replace_block(draft, "field priority", "priority: LOW\n")
    });

    assert_eq!(data_tip(&trail), resolved_tip.unwrap());
    let shown = trail.json(&["task", "show", &task.key]);
    assert_eq!(shown["priority"], "LOW");
    assert_eq!(shown["conflicts"], json!([]));
    let history = trail.json(&["task", "history", &task.key]);
    assert_eq!(history.as_array().unwrap().len(), 5);
    assert_eq!(history[4]["op"], "set_field");
}

#[test]
fn replacing_a_body_block_with_empty_text_records_one_resolving_write() {
    let trail = repo();
    let task = Item::new(&trail, "Body resolution");
    let [first, second] = [r#"{"body":"First"}"#, r#"{"body":"Second"}"#]
        .map(|payload| task.record(OpKind::SetBody, 2, payload, vec![]));
    let conflict = task.conflict("body", &[&first, &second]);
    let id = conflict.id().to_string();
    append_records(|| trail.backend(), &[first, second, conflict]);
    edit_markdown(&trail, &task.key, |draft| replace_block(draft, "body", ""));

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
    edit_markdown(&trail, &task.key, |draft| {
        replace_block(draft, "field status", "status: COMPLETE\n")
    });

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
    let resolve = task.record(
        OpKind::SetField,
        4,
        r#"{"field":"status","value":"COMPLETE"}"#,
        vec![id],
    );
    let resolve_id = resolve.id();
    let mut resolved_tip = None;
    edit_markdown(&trail, &task.key, |draft| {
        append_records(|| trail.backend(), &[resolve]);
        resolved_tip = Some(data_tip(&trail));
        replace_block(draft, "field status", "status: COMPLETE\n")
    });

    assert_eq!(data_tip(&trail), resolved_tip.unwrap());

    let shown = trail.json(&["task", "show", &task.key]);
    assert_eq!(shown["status"], "COMPLETE");
    let records = records(&trail, EntityType::Task, task.id);
    assert_eq!(records.len(), 5);
    assert_eq!(records[4].id(), resolve_id);
}

#[test]
fn reopening_with_a_draft_or_command_clears_a_conflicted_resolution() {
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
    trail.ok(&["task", "update", &cli.key, "--status", "IN PROGRESS"]);
    edit_markdown(&trail, &hand.key, |draft| {
        assert!(
            draft.contains("<<<<<<< conflict field resolution"),
            "{draft}"
        );
        draft.replace("status: COMPLETE", "status: IN PROGRESS")
    });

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
fn task_state_rules_apply_to_the_values_in_a_draft() {
    let trail = repo();
    let task = Item::new(&trail, "Choose status and resolution");
    let show = ["task", "show", &task.key];
    let command = trail.run(&["task", "update", &task.key, "--status", "COMPLETE"]);
    assert_eq!(command.code, 1);
    let reason = "A completed task needs a resolution";
    assert!(command.stderr.contains(&format!("Error: {reason}")));

    assert_refused_draft(&trail, &task.key, reason, |draft| {
        draft.replace("status: NOT STARTED\n", "status: COMPLETE\n")
    });
    edit_markdown(&trail, &task.key, |draft| {
        draft.replace(
            "status: NOT STARTED\n",
            "resolution: DONE\nstatus: COMPLETE\n",
        )
    });
    assert_eq!(trail.json(&show)["resolution"], "DONE");
    assert_refused_draft(&trail, &task.key, reason, |draft| {
        draft.replace("resolution: DONE\n", "")
    });
    assert_refused_draft(
        &trail,
        &task.key,
        "An open task can't have a resolution",
        |draft| {
            draft
                .replace("status: COMPLETE\n", "status: IN PROGRESS\n")
                .replace("resolution: DONE\n", "resolution: WONTFIX\n")
        },
    );

    edit_markdown(&trail, &task.key, |draft| {
        draft
            .replace("status: COMPLETE\n", "status: IN PROGRESS\n")
            .replace("resolution: DONE\n", "")
    });
    let shown = trail.json(&show);
    assert_eq!(shown["status"], "IN PROGRESS");
    assert_eq!(shown.get("resolution"), None);
}

#[test]
fn a_stale_replacement_that_differs_from_the_tip_is_still_a_write() {
    let trail = repo();
    let (task, id) = priority_conflict(&trail);
    edit_markdown(&trail, &task.key, |draft| {
        append_records(|| trail.backend(), &[resolve_priority(&task, id, "LOW")]);
        replace_block(draft, "field priority", "priority: HIGH\n")
    });

    let shown = trail.json(&["task", "show", &task.key]);
    assert_eq!(shown["priority"], "HIGH");
    let history = trail.json(&["task", "history", &task.key]);
    assert_eq!(history.as_array().unwrap().len(), 6);
    assert_eq!(history[5]["source"], "manual_edit");
    assert_eq!(history[5]["set"], json!({"priority":"HIGH"}));
    assert_eq!(history[5]["resolves"], json!([]));
}

#[test]
fn a_draft_names_conflicts_open_at_the_tip_not_at_the_start_of_editing() {
    let trail = repo();
    let (task, old_id) = priority_conflict(&trail);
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
    edit_markdown(&trail, &task.key, |draft| {
        append_records(|| trail.backend(), &[resolve, high, medium, new_conflict]);
        replace_block(draft, "field priority", &format!("priority: {chosen}\n"))
    });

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
    let run = |dir: &Path, args: &[&str]| {
        let result = trail.run_in(dir, args);
        assert_eq!(result.code, 0, "{args:?}: {}", result.stderr);
        result.stdout
    };
    edit_markdown(&trail, key, |draft| {
        draft.replacen("title: Task\n", "title: Task\nlegacy_keys: [TRAIL-12]\n", 1)
    });
    let remote = trail.fixture.bare_repo("remote");
    trail.fixture.git(
        &trail.dir,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    trail.ok(&["sync", "--push"]);
    let linked = trail.fixture.git_worktree(&trail.dir, "linked");
    run(&linked, &["sync", "--push"]);
    let original = run(&linked, &["md", "show", key]);
    assert!(original.contains("legacy_keys: [\"TRAIL-12\"]\n"));
    assert!(original.ends_with("\n\nOriginal body\n"));

    trail.fixture.git(
        trail.fixture.root(),
        &["clone", "-q", remote.to_str().unwrap(), "other"],
    );
    let other = trail.fixture.root().join("other");
    run(&other, &["sync", "--push"]);
    let mut merged_conflicts = None;
    edit_markdown_in(&trail, &linked, key, |draft| {
        assert_eq!(draft, original);
        for (dir, side, legacy_keys) in [
            (&trail.dir, "Alpha", "TRAIL-13"),
            (&other, "Beta", "TRAIL-14"),
        ] {
            edit_markdown_in(&trail, dir, key, |draft| {
                draft
                    .replace(
                        "legacy_keys: [\"TRAIL-12\"]\n",
                        &format!("legacy_keys: [{legacy_keys}]\n"),
                    )
                    .replace("Original body", side)
            });
        }
        trail.ok(&["sync", "--push"]);
        run(&other, &["sync", "--push"]);
        trail.ok(&["sync", "--push"]);
        let shown = trail.json(&["task", "show", key]);
        let conflicts = shown["conflicts"].as_array().unwrap();
        assert_eq!(conflicts.len(), 2);
        merged_conflicts = Some(conflicts.clone());

        draft
            .replace("legacy_keys: [\"TRAIL-12\"]\n", "")
            .replace("\n\nOriginal body\n", "\n")
    });
    let conflicts = merged_conflicts.unwrap();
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
    for (part, change) in [("field:legacy_keys", cleared), ("body", emptied)] {
        let conflict = conflicts
            .iter()
            .find(|entry| entry["part"] == part)
            .unwrap();
        assert_eq!(change["source"], "manual_edit");
        assert_eq!(change["resolves"], conflict["ids"]);
    }
    assert!(!run(&linked, &["md", "show", key]).contains("<<<<<<<"));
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
fn task_show_keeps_conflict_values_in_the_cache_without_merge_parents() {
    let trail = repo();
    let (task, _) = priority_conflict(&trail);
    let cold = trail.json(&["task", "show", &task.key]);
    let bytes = fs::read(
        trail
            .dir
            .join(".git/trail/cache/records")
            .join(task.id.to_string()),
    )
    .unwrap();

    assert_eq!(cold["conflicts"].as_array().unwrap().len(), 1);
    assert!(
        !bytes
            .windows(b"\"parents\"".len())
            .any(|window| window == b"\"parents\"")
    );
    assert!(
        !bytes
            .windows(b"\"entity_type\"".len())
            .any(|window| window == b"\"entity_type\"")
    );
    assert_eq!(trail.json(&["task", "show", &task.key]), cold);
}

#[test]
fn task_show_rebuilds_a_cache_with_too_few_distinct_conflict_sides() {
    let trail = repo();
    let (task, _) = priority_conflict(&trail);
    let cold = trail.json(&["task", "show", &task.key]);
    rewrite_cached_task(&trail, &task, |record| {
        let sides = record["conflicts"][0]["values"]["field"]["sides"]
            .as_array_mut()
            .unwrap();
        sides[1] = sides[0].clone();
    });

    assert_eq!(trail.json(&["task", "show", &task.key]), cold);
}

fn rewrite_cached_task(trail: &Trail, task: &Item, edit: impl FnOnce(&mut serde_json::Value)) {
    let cache = trail
        .dir
        .join(".git/trail/cache/records")
        .join(task.id.to_string());
    let bytes = fs::read(&cache).unwrap();
    let header_end = bytes
        .iter()
        .enumerate()
        .filter(|&(_, byte)| *byte == b'\n')
        .nth(1)
        .unwrap()
        .0
        + 1;
    let (header, hashed) = bytes.split_at(header_end);
    let (_, keyed) = hashed.split_at(blake3::OUT_LEN);
    let (key, json) = keyed.split_at(20);
    let mut record: serde_json::Value = serde_json::from_slice(json).unwrap();
    edit(&mut record);
    let payload = [key, &serde_json::to_vec(&record).unwrap()].concat();
    let rewritten = [header, blake3::hash(&payload).as_bytes(), &payload].concat();
    fs::write(cache, rewritten).unwrap();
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

    let contents = show_markdown(&trail, &task.key);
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
fn selecting_a_body_side_keeps_its_shorter_literal_conflict_markers() {
    let trail = repo();
    let task = Item::new(&trail, "Body conflict");
    let quoted = "jj left a conflict:\n\n```text\n<<<<<<< conflict 1 of 1\n%%%%%%% diff from base\n+left\n+++++++ right\nright\n>>>>>>> conflict 1 of 1 ends\n```";
    let [left, right] = [quoted, "Fix the rebase fallout."].map(|body| {
        task.record(
            OpKind::SetBody,
            2,
            &json!({"body": body}).to_string(),
            vec![],
        )
    });
    let conflict = task.conflict("body", &[&left, &right]);
    append_records(|| trail.backend(), &[left, right, conflict]);

    edit_markdown(&trail, &task.key, |draft| {
        let (frontmatter, block) = draft.split_once("\n---\n\n").unwrap();
        assert!(block.starts_with("<<<<<<<< conflict body"), "{block}");
        assert!(block.contains(quoted), "{block}");
        format!("{frontmatter}\n---\n\n{quoted}\n")
    });

    let shown = trail.json(&["task", "show", &task.key]);
    assert_eq!(shown["body"], quoted);
    assert_eq!(shown["conflicts"], json!([]));
}

#[test]
fn editing_inside_a_body_conflict_keeps_the_draft_without_writing_a_change() {
    let trail = repo();
    let task = Item::new(&trail, "Body conflict");
    let [first, second] = [r#"{"body":"Body side one"}"#, r#"{"body":"Body side two"}"#]
        .map(|payload| task.record(OpKind::SetBody, 2, payload, vec![]));
    let conflict = task.conflict("body", &[&first, &second]);
    append_records(|| trail.backend(), &[first, second, conflict]);

    assert_refused_draft(
        &trail,
        &task.key,
        "A conflict block was added or edited without removing its markers",
        |draft| {
            assert!(draft.contains("<<<<<<< conflict body"), "{draft}");
            draft.replace("\nBody side one\n", "\nChanged inside the block\n")
        },
    );
}

#[test]
fn removing_the_block_of_a_required_field_keeps_the_draft_without_writing_a_change() {
    let trail = repo();
    let (task, _) = priority_conflict(&trail);

    assert_refused_draft(&trail, &task.key, "This field can't be unset", |draft| {
        replace_block(draft, "field priority", "")
    });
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

    let contents = show_markdown(&trail, &task.key);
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

    rewrite_cached_task(&trail, &task, |record| {
        let bad = &mut record["conflicts"][0]["values"]["field"]["sides"][0]["value"]["value"];
        assert!(bad.is_string());
        *bad = json!("A label, not an ID");
    });
    assert_eq!(trail.json(&["task", "show", &task.key]), shown);
    assert_eq!(trail.json(&["task", "show", &task.key]), shown);
}

#[test]
fn md_show_displays_the_conflict_instead_of_the_projected_field() {
    let trail = repo();
    let (task, _) = priority_conflict(&trail);
    let contents = show_markdown(&trail, &task.key);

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
