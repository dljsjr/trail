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
        let mut ids: Vec<_> = parents.iter().map(|record| record.id()).collect();
        ids.sort();
        let parents = ids
            .iter()
            .map(|id| format!(r#""{id}""#))
            .collect::<Vec<_>>()
            .join(",");
        self.record(
            OpKind::Conflict, 3,
            &format!(r#"{{"kind":"concurrent","metadata":{{"base":"{id}"}},"parents":[{parents}],"targets":[{{"entity":"{id}","part":"{part}"}}]}}"#, id=self.id),
            vec![],
        )
    }
}

fn repo() -> Trail {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    trail
}

fn refresh_pages(trail: &Trail) {
    trail.ok(&["project", "create", "OPS", "--name", "Operations"]);
}

fn task_page(trail: &Trail, task: &Item) -> String {
    let path = trail.dir.join(format!(".trail/tasks/APP/{}.md", task.key));
    std::fs::read_to_string(path).unwrap()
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
    refresh_pages(&trail);

    let page = task_page(&trail, &task);
    assert!(page.ends_with("---\n\n<<<<<<< conflict body\n+++++++ side 1 of 3\nFirst\n------- base\n+++++++ side 2 of 3\nSecond\n+++++++ side 3 of 3\nThird\n\n>>>>>>> conflict body ends\n"), "{page}");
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
fn a_hand_edit_inside_a_rendered_body_conflict_is_held_without_writing_a_change() {
    let trail = repo();
    let task = Item::new(&trail, "Body conflict");
    let [first, second] = [r#"{"body":"Body side one"}"#, r#"{"body":"Body side two"}"#]
        .map(|payload| task.record(OpKind::SetBody, 2, payload, vec![]));
    let conflict = task.conflict("body", &[&first, &second]);
    append_records(|| trail.backend(), &[first, second, conflict]);
    refresh_pages(&trail);
    let path = trail.dir.join(format!(".trail/tasks/APP/{}.md", task.key));
    let rendered = task_page(&trail, &task);
    assert!(rendered.contains("<<<<<<< conflict body"));
    let edited = rendered.replace("\nBody side one\n", "\nChanged inside the block\n");
    assert_ne!(edited, rendered);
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
            .contains("Trail can't import changes to a conflict block yet")
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), edited);
    assert_eq!(trail.git(&["rev-parse", "refs/trail/tasks"]), before);
}

#[test]
fn a_rule_note_in_a_task_log_is_written_on_the_target_project_page() {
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
    refresh_pages(&trail);

    let marker = format!("<<<<<<< conflict rule future_rule {id}");
    let project_page =
        std::fs::read_to_string(trail.dir.join(".trail/tasks/APP/PROJECT.md")).unwrap();
    assert!(project_page.contains(&marker), "{project_page}");
    assert!(task_page(&trail, &task).contains(&marker));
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
    refresh_pages(&trail);

    let page = task_page(&trail, &task);
    assert!(page.contains("assignee: Test User\n"), "{page}");
    assert!(page.contains(&format!("assignee: {missing}\n")), "{page}");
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
    append_records(|| trail.backend(), &[bug, child, conflict]);
    refresh_pages(&trail);

    let page = task_page(&trail, &task);
    assert!(
        page.contains(&format!(
            "project: APP\nkind: SUBTASK\nparent: {}\n",
            parent.key
        )),
        "{page}"
    );
    assert!(page.contains("project: APP\nkind: BUG\n"), "{page}");
    assert!(
        page.contains("||||||| base\nproject: APP\nkind: TASK\n"),
        "{page}"
    );
    assert_eq!(
        trail.json(&["task", "show", &task.key])["conflicts"][0]["sides"],
        json!([
            {"project":"APP", "kind":"BUG", "parent":null},
            {"project":"APP", "kind":"SUBTASK", "parent":parent.key},
        ])
    );
}

#[test]
fn a_rendered_task_shows_the_conflict_instead_of_the_projected_field() {
    let trail = repo();
    let (task, _) = priority_conflict(&trail);
    refresh_pages(&trail);
    let page = task_page(&trail, &task);

    assert!(
        page.contains(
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
        "{page}"
    );
}
