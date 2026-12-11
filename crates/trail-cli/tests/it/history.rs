use serde_json::json;
use trail_id::{EntityId, OpId};
use trail_nonce::Nonce;
use trail_op::{
    Author, CanonicalObject, EntityType, ImportProvenance, OpKind, Operation, OperationData,
    Origin, Record, Source, Subject,
};
use trail_store::{NewOperation, NewOrigin, Store};
use trail_testkit::{append_records, append_unchecked_record};

use crate::{Trail, sync::bare_remote};

fn task() -> (Trail, String) {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let key = trail.json(&["task", "create", "-p", "APP", "-t", "First"])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    (trail, key)
}

const SOURCE_COMMIT: &str = "1234567890abcdef1234567890abcdef12345678";
const SOURCE_PATH: &str = ".trail/tasks/APP/APP-5 résumé.md";

fn append_import(trail: &Trail, key: &str) -> Record {
    append_import_with(trail, key, Clone::clone)
}

fn append_import_with(
    trail: &Trail,
    key: &str,
    payload: impl FnOnce(&CanonicalObject) -> CanonicalObject,
) -> Record {
    let task = trail.json(&["task", "show", key]);
    let entity = task["id"].as_str().unwrap().parse().unwrap();
    let store = Store::open(trail.backend()).unwrap();
    let original = store
        .snapshot()
        .unwrap()
        .log(EntityType::Task, entity)
        .unwrap()
        .unwrap();
    let create = original.records().first().operation();
    let trail_payload::Payload::Create(mut imported) = trail_payload::decode(create).unwrap()
    else {
        panic!("expected task create")
    };
    let Some(trail_payload::TaskLocation::Parent(project)) = imported.location else {
        panic!("expected a project parent")
    };
    let kind = imported.fields.remove(&trail_schema::fields::KIND).unwrap();
    imported.location = Some(trail_payload::TaskLocation::Legacy(
        trail_payload::Placement {
            project,
            parent: None,
            kind: kind.as_str().unwrap().to_owned(),
        },
    ));
    let imported = trail_payload::encode_create(imported).unwrap();
    let mut lock = store.lock(|_| {}).unwrap();
    let mut txn = lock.txn().unwrap();
    let staged = txn
        .append(
            EntityType::Task,
            None,
            vec![NewOperation {
                kind: OpKind::Create,
                origin: NewOrigin::Import {
                    author: create.origin().author().unwrap(),
                    provenance: ImportProvenance::new(SOURCE_COMMIT.parse().unwrap(), SOURCE_PATH)
                        .unwrap(),
                },
                payload: payload(&imported),
                ts: create.ts,
                resolves: Default::default(),
            }],
        )
        .unwrap()
        .first()
        .clone();
    txn.commit(&trail_backend_gix::CommitMeta {
        name: "Test User",
        email: "test@example.com",
        seconds: 0,
        message: "Import a task",
    })
    .unwrap()
    .confirm()
    .unwrap();
    staged
}

#[test]
fn imported_task_history_names_the_git_snapshot_in_json() {
    let (trail, old_key) = task();
    let create = append_import(&trail, &old_key);
    let imported = create.entity().to_string();

    let history = trail.json(&["task", "history", &imported]);

    assert_eq!(history[0]["source"], "import");
    assert_eq!(history[0]["id"], create.id().to_string());
    assert_eq!(
        history[0]["provenance"],
        json!({"commit": SOURCE_COMMIT, "path": SOURCE_PATH})
    );
}

#[test]
fn imported_task_history_names_the_git_snapshot_in_text() {
    let (trail, old_key) = task();
    let imported = append_import(&trail, &old_key).entity().to_string();

    let history = trail.ok(&["task", "history", &imported]);

    assert!(
        history
            .lines()
            .any(|line| line == format!("  Imported from {SOURCE_COMMIT}: {SOURCE_PATH}")),
        "{history}"
    );
}

#[test]
fn normal_reads_refuse_an_unknown_member_in_an_imported_create_payload() {
    let (trail, key) = task();
    append_import_with(&trail, &key, |create| {
        let text = String::from_utf8(create.to_bytes().unwrap()).unwrap();
        let text = text.replacen(r#","placement""#, r#","other":42,"placement""#, 1);
        CanonicalObject::from_bytes(text.as_bytes()).unwrap()
    });

    let failed = trail.run(&["task", "list"]);

    assert_eq!(failed.code, 1);
    assert!(failed.stdout.is_empty());
    assert!(
        failed.stderr.starts_with("Error: Trail data is damaged:"),
        "{}",
        failed.stderr
    );
    assert!(
        failed.stderr.contains("unknown field `other`"),
        "{}",
        failed.stderr
    );
}

fn stored_records(trail: &Trail, entity: EntityId) -> Vec<Record> {
    Store::open(trail.backend())
        .unwrap()
        .snapshot()
        .unwrap()
        .log(EntityType::Task, entity)
        .unwrap()
        .unwrap()
        .into_parts()
        .1
        .into_vec()
}

#[test]
fn sync_keeps_import_provenance_verbatim_with_divergent_ordinary_edits() {
    let (seed, original_key) = task();
    let remote = bare_remote(&seed, "origin");
    let adopt = Trail::default();
    let advance = Trail::default();
    for reader in [&adopt, &advance] {
        reader.git(&["remote", "add", "origin", remote.to_str().unwrap()]);
    }
    seed.ok(&["sync", "--push"]);
    advance.ok(&["sync"]);
    let create = append_import(&seed, &original_key);
    let id = create.entity().to_string();
    seed.ok(&["sync", "--push"]);

    adopt.ok(&["sync"]);
    advance.ok(&["sync"]);
    for reader in [&adopt, &advance] {
        assert_eq!(
            stored_records(reader, create.entity()),
            std::slice::from_ref(&create)
        );
        assert_eq!(reader.json(&["task", "show", &id])["title"], "First");
    }
    adopt.ok(&["task", "update", &id, "--priority", "LOW"]);
    advance.ok(&["task", "update", &id, "--priority", "HIGH"]);
    let edits = [&adopt, &advance].map(|peer| {
        let edit = stored_records(peer, create.entity()).pop().unwrap();
        assert!(edit.as_bytes().ends_with(br#""v":1}"#));
        edit
    });
    advance.ok(&["sync", "--push"]);
    adopt.ok(&["sync"]);

    let merged = stored_records(&adopt, create.entity());
    for original in [&create, &edits[0], &edits[1]] {
        let held = merged
            .iter()
            .find(|record| record.id() == original.id())
            .unwrap();
        assert_eq!(held.as_bytes(), original.as_bytes());
    }
    let history = adopt.json(&["task", "history", &id]);
    assert_eq!(
        history[0]["provenance"],
        json!({"commit": SOURCE_COMMIT, "path": SOURCE_PATH})
    );
    assert_eq!(history[3]["source"], "merge");
    assert_eq!(history[3]["op"], "conflict");
    assert_eq!(history[3].get("provenance"), None);
}

#[test]
fn task_history_lists_each_change_in_json_with_its_author_time_and_source() {
    let (trail, key) = task();
    let picked = trail.json(&["task", "pickup", &key]);

    let history = trail.json(&["task", "history", &key]);

    let [create, status, assignee] = history.as_array().unwrap().as_slice() else {
        panic!("expected three changes: {history}");
    };
    assert_eq!(create["op"], "create");
    assert_eq!(create["set"]["title"], "First");
    assert_eq!(create["set"]["project"], "APP");
    for change in [create, status, assignee] {
        assert_eq!(change["source"], "command");
        assert_eq!(change["author"], picked["reporter"]);
        assert_eq!(change.get("provenance"), None);
    }
    assert_eq!(create["time"], picked["created_at"]);
    assert_eq!(assignee["time"], picked["updated_at"]);
    let mut set = [status["set"].clone(), assignee["set"].clone()];
    set.sort_by_key(ToString::to_string);
    assert_eq!(
        set,
        [
            json!({"assignee": picked["assignee"]}),
            json!({"status": "IN PROGRESS"}),
        ]
    );
}

#[test]
fn task_history_prints_text_by_default() {
    let (trail, key) = task();

    let stdout = trail.ok(&["task", "history", &key]);

    let mut lines = stdout.lines();
    let heading = lines.next().unwrap();
    assert!(heading.ends_with("  command  Test User"), "{stdout}");
    assert_eq!(lines.next(), Some("  Created the task"));
    assert_eq!(lines.next(), Some("  project: APP"));
    assert!(stdout.ends_with("  title: First\n"), "{stdout}");
}

#[test]
fn create_history_names_a_subtasks_parent_without_a_project() {
    let (trail, parent) = task();
    let child = trail.json(&[
        "task", "create", "-p", "APP", "-t", "Child", "--parent", &parent,
    ]);
    let key = child["key"].as_str().unwrap();

    let history = trail.json(&["task", "history", key]);
    let created = &history[0]["set"];
    assert!(created.get("project").is_none());
    assert_eq!(created["kind"], "SUBTASK");
    assert_eq!(created["parent"], parent);
    assert_eq!(created.get("body"), None);
    assert!(trail.ok(&["task", "history", key]).contains(&format!(
        "  Created the task\n  kind: SUBTASK\n  parent: {parent}\n"
    )));
}

#[test]
fn task_history_of_a_task_that_does_not_exist_fails() {
    let (trail, _) = task();

    let run = trail.run(&["task", "history", "APP-zzzz"]);

    assert_eq!(run.code, 1);
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr
            .starts_with("Error: No task matches `APP-zzzz`\n"),
        "{}",
        run.stderr
    );
}

/// A hand edit and an open conflict, plus the setter that would close it.
fn hand_edit_and_merge(trail: &Trail, key: &str) -> (OpId, Record) {
    let task = trail.json(&["task", "show", key]);
    let history = trail.json(&["task", "history", key]);
    let entity: EntityId = task["id"].as_str().unwrap().parse().unwrap();
    let base = history[0]["id"].as_str().unwrap();
    let author = history[0]["author"]["id"].as_str().unwrap();
    let record = |kind, lamport: u64, source, resolves: Vec<OpId>, payload: &str| {
        let by_hand = source == Source::ManualEdit;
        Operation::new(
            EntityType::Task,
            kind,
            Subject::Change(entity),
            if by_hand {
                Origin::ManualEdit {
                    nonce: Nonce::generate().unwrap(),
                    author: Author::Identity(author.parse().unwrap()),
                }
            } else {
                Origin::Merge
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
    };
    let edit = record(
        OpKind::SetField,
        2,
        Source::ManualEdit,
        vec![],
        r#"{"field":"title","value":"Edited by hand"}"#,
    );
    let [low, high] = ["LOW", "HIGH"].map(|value| {
        record(
            OpKind::SetField,
            2,
            Source::ManualEdit,
            vec![],
            &format!(r#"{{"field":"priority","value":"{value}"}}"#),
        )
    });
    let mut parents = [low.id(), high.id()];
    parents.sort();
    let [left, right] = parents;
    let target = format!(r#"{{"entity":"{entity}","part":"field:priority"}}"#);
    let conflict = record(
        OpKind::Conflict,
        3,
        Source::Merge,
        vec![],
        &format!(
            r#"{{"kind":"concurrent","metadata":{{"base":"{base}"}},"parents":["{left}","{right}"],"targets":[{target}]}}"#
        ),
    );
    let resolve = record(
        OpKind::SetField,
        4,
        Source::Merge,
        vec![conflict.id()],
        r#"{"field":"priority","value":"LOW"}"#,
    );
    let id = conflict.id();
    append_records(|| trail.backend(), &[edit, low, high, conflict]);
    (id, resolve)
}

#[test]
fn a_writer_resolve_without_a_value_is_damaged_data() {
    for source in ["command", "manual_edit"] {
        let (trail, key) = task();
        let original = trail.json(&["task", "history", &key]);
        let author = original[0]["author"]["id"].as_str().unwrap();
        let (conflict, setter) = hand_edit_and_merge(&trail, &key);
        let entity = setter.entity();
        let line = format!(
            r#"{{"author":"{author}","entity":"{entity}","lamport":4,"nonce":"00000000000000000000000000","op":"resolve","payload":{{"parents":[],"targets":[{{"entity":"{entity}","part":"field:priority"}}]}},"resolves":["{conflict}"],"source":"{source}","ts":1796000000000,"type":"task","v":1}}"#
        );
        append_unchecked_record(
            || trail.backend(),
            EntityType::Task,
            entity,
            line.as_bytes(),
        );
        let store = Store::open(trail.backend()).unwrap();
        let tree = store
            .head()
            .unwrap()
            .log_location(EntityType::Task, entity)
            .unwrap()
            .unwrap()
            .object_id();
        let entries = trail.backend().tree(tree).unwrap();
        let [chunk] = entries.as_slice() else {
            panic!("the fixture has one history part");
        };
        let name = std::str::from_utf8(&chunk.name).unwrap();

        let failed = trail.run(&["task", "history", &key]);

        assert_eq!(failed.code, 1, "{source}: {}", failed.stderr);
        assert!(failed.stdout.is_empty());
        assert_eq!(
            failed.stderr,
            format!(
                "Error: Trail data is damaged: the history of item {entity} in Git tree {tree} isn't valid\n\
                 Caused by:\n\
                 1: Couldn't read line 6 of history part {name}\n\
                 2: Only a merge can close a conflict without setting a value\n"
            )
        );
    }
}

#[test]
fn task_history_marks_a_hand_edit_and_what_a_merge_appended() {
    let (trail, key) = task();
    let (_, resolve) = hand_edit_and_merge(&trail, &key);
    append_records(|| trail.backend(), &[resolve]);

    let history = trail.json(&["task", "history", &key]);
    let text = trail.ok(&["task", "history", &key]);

    let sources: Vec<_> = history
        .as_array()
        .unwrap()
        .iter()
        .map(|change| change["source"].as_str().unwrap())
        .collect();
    assert_eq!(
        sources,
        [
            "command",
            "manual_edit",
            "manual_edit",
            "manual_edit",
            "merge",
            "merge"
        ]
    );
    assert!(
        history.as_array().unwrap()[1..4]
            .iter()
            .any(|change| change["set"]["title"] == "Edited by hand")
    );
    assert_eq!(history[4].get("author"), None);
    assert_eq!(history[4]["conflict"]["kind"], "concurrent");
    assert_eq!(history[5]["resolves"], json!([history[4]["id"]]));
    assert!(text.contains("  manual_edit  Test User\n"), "{text}");
    assert!(text.contains(&format!("\n  Recorded a conflict: {key} priority\n\n")));
    assert!(
        text.ends_with("  merge\n  priority: LOW\n  Resolved a conflict\n"),
        "{text}"
    );
}
