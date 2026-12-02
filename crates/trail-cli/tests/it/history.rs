use std::path::Path;

use serde_json::json;
use trail_backend_gix::Git;
use trail_fsync::Durability;
use trail_id::{EntityId, OpId};
use trail_nonce::Nonce;
use trail_op::{CanonicalObject, EntityType, OpKind, Operation, Source};
use trail_testkit::append_records;

use crate::Trail;

fn task() -> (Trail, String) {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let key = trail.json(&["task", "create", "-p", "APP", "-t", "First"])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    (trail, key)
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
    assert!(heading.contains("  command  Test User ("), "{stdout}");
    assert_eq!(lines.next(), Some("  Created the task"));
    assert_eq!(lines.next(), Some("  project: APP"));
    assert!(stdout.ends_with("  title: First\n"), "{stdout}");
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

/// A hand edit as drift import commits it, and the conflict and resolve that a
/// merge appends, written into the tasks ref (storage spec 12.6, 13.6).
fn hand_edit_and_merge(trail: &Trail, key: &str) {
    let task = trail.json(&["task", "show", key]);
    let history = trail.json(&["task", "history", key]);
    let entity: EntityId = task["id"].as_str().unwrap().parse().unwrap();
    let base = history[0]["id"].as_str().unwrap();
    let author = history[0]["author"]["id"].as_str().unwrap();
    let record = |kind, lamport, source, resolves: Vec<OpId>, payload: &str| {
        let by_hand = source == Source::ManualEdit;
        Operation {
            entity_type: EntityType::Task,
            kind,
            entity: Some(entity),
            lamport,
            resolves,
            nonce: by_hand.then(Nonce::generate),
            ts: 1_796_000_000_000,
            author: by_hand.then(|| author.parse().unwrap()),
            source,
            meta: None,
            payload: CanonicalObject::from_bytes(payload.as_bytes()).unwrap(),
        }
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
    let target = format!(r#"{{"entity":"{entity}","part":"field:priority"}}"#);
    let conflict = record(
        OpKind::Conflict,
        3,
        Source::Merge,
        vec![],
        &format!(
            r#"{{"kind":"concurrent","metadata":{{"base":"{base}"}},"parents":["{base}"],"targets":[{target}]}}"#
        ),
    );
    let resolve = record(
        OpKind::Resolve,
        4,
        Source::Merge,
        vec![conflict.id()],
        &format!(r#"{{"parents":["{base}"],"targets":[{target}],"value":"LOW"}}"#),
    );
    append_records(|| open_git(&trail.dir), &[edit, conflict, resolve]);
}

fn open_git(repository: &Path) -> Git {
    let checked = trail_repo_check::check(trail_discover::discover(repository).unwrap()).unwrap();
    Git::open(&checked, Durability::Off).unwrap()
}

#[test]
fn task_history_marks_a_hand_edit_and_what_a_merge_appended() {
    let (trail, key) = task();
    hand_edit_and_merge(&trail, &key);

    let history = trail.json(&["task", "history", &key]);
    let text = trail.ok(&["task", "history", &key]);

    let sources: Vec<_> = history
        .as_array()
        .unwrap()
        .iter()
        .map(|change| change["source"].as_str().unwrap())
        .collect();
    assert_eq!(sources, ["command", "manual_edit", "merge", "merge"]);
    assert_eq!(history[1]["set"]["title"], "Edited by hand");
    assert_eq!(history[2]["author"], json!(null));
    assert_eq!(history[2]["conflict"]["kind"], "concurrent");
    assert_eq!(history[3]["resolves"], json!([history[2]["id"]]));
    assert!(text.contains("  manual_edit  Test User ("), "{text}");
    assert!(text.contains(&format!("\n  Recorded a conflict: {key} priority\n\n")));
    assert!(
        text.ends_with("  merge\n  priority: LOW\n  Resolved a conflict\n"),
        "{text}"
    );
}
