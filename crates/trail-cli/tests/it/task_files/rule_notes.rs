use std::{fs, path::PathBuf};

use crate::{Trail, sync::bare_remote};

use super::{run_while_write_locked, task_file};

struct SplitParent {
    closed: Trail,
    open: Trail,
    parent: TaskName,
    child: TaskName,
}

struct TaskName {
    id: String,
    key: String,
}

impl TaskName {
    fn from_reply(reply: &serde_json::Value) -> Self {
        Self {
            id: reply["id"].as_str().unwrap().to_owned(),
            key: reply["key"].as_str().unwrap().to_owned(),
        }
    }
}

impl SplitParent {
    fn new() -> Self {
        let (closed, parent, _) = task_file("Parent");
        let parent = TaskName::from_reply(&closed.json(&["task", "show", &parent]));
        let remote = bare_remote(&closed, "origin");
        closed.ok(&["sync", "--push"]);
        let open = Trail::default();
        open.git(&["remote", "add", "origin", remote.to_str().unwrap()]);
        open.ok(&["sync"]);
        closed.ok(&["task", "complete", &parent.id, "--resolution", "DONE"]);
        closed.ok(&["sync", "--push"]);
        let child = TaskName::from_reply(&open.json(&[
            "task", "create", "-p", "APP", "-t", "Child", "--parent", &parent.id,
        ]));
        let parent = TaskName::from_reply(&open.json(&["task", "show", &parent.id]));
        Self {
            closed,
            open,
            parent,
            child,
        }
    }

    fn note(&self) -> String {
        format!(
            "Task `{}` is complete while subtask `{}` is open.",
            self.parent.key, self.child.key
        )
    }

    fn edit_parent_open(&self) -> String {
        let original = rendered_task(&self.open, &self.parent.key);
        assert!(original.contains("status: COMPLETE\n"), "{original}");
        let edited = original
            .replace("resolution: DONE\n", "")
            .replace("status: COMPLETE\n", "status: IN PROGRESS\n");
        fs::write(path(&self.open, &self.parent.key), &edited).unwrap();
        edited
    }
}

fn path(trail: &Trail, key: &str) -> PathBuf {
    trail.dir.join(format!(".trail/tasks/APP/{key}.md"))
}

fn rendered_task(trail: &Trail, key: &str) -> String {
    fs::read_to_string(path(trail, key)).unwrap()
}

fn tip(trail: &Trail) -> String {
    trail.git(&["rev-parse", "refs/trail/data"])
}

fn operation_ids(trail: &Trail, task: &TaskName) -> Vec<String> {
    trail
        .json(&["task", "history", &task.id])
        .as_array()
        .unwrap()
        .iter()
        .map(|change| change["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn divergent_sync_writes_the_note_even_on_a_task_with_unchanged_history() {
    let split = SplitParent::new();
    let child_history = operation_ids(&split.open, &split.child);
    let parent_history = operation_ids(&split.closed, &split.parent);
    let note = split.note();
    assert!(!rendered_task(&split.open, &split.child.key).contains(&note));

    assert_eq!(split.open.json(&["sync", "--push"])["integrated"], 1);

    for key in [&split.parent.key, &split.child.key] {
        let file = rendered_task(&split.open, key);
        let frontmatter = file.split("---\n").nth(1).unwrap();
        assert!(
            frontmatter
                .lines()
                .any(|line| line.starts_with('#') && line.contains(&note)),
            "missing rule note on {key}:\n{file}"
        );
    }
    assert_eq!(operation_ids(&split.open, &split.child), child_history);
    assert_eq!(operation_ids(&split.open, &split.parent), parent_history);
}

#[test]
fn showing_the_child_imports_a_repair_to_its_parent_and_refreshes_both_files() {
    let split = SplitParent::new();
    split.open.ok(&["sync", "--push"]);
    let child_history = operation_ids(&split.open, &split.child);
    split.edit_parent_open();

    let child = split.open.json(&["task", "show", &split.child.id]);

    assert_eq!(child["rule_conflicts"], serde_json::json!([]));
    for key in [&split.parent.key, &split.child.key] {
        assert!(!rendered_task(&split.open, key).contains(&split.note()));
    }
    assert_eq!(operation_ids(&split.open, &split.child), child_history);
}

#[test]
fn showing_a_conflicted_task_ignores_a_pending_edit_on_an_ordinary_relation_peer() {
    let split = SplitParent::new();
    let trail = &split.open;
    trail.ok(&["sync", "--push"]);
    let peer = TaskName::from_reply(&trail.json(&["task", "create", "-p", "APP", "-t", "Peer"]));
    trail.ok(&["task", "update", &split.parent.id, "--related", &peer.id]);
    let before = tip(trail);
    let original = rendered_task(trail, &peer.key);
    assert!(original.contains("title: Peer\n"), "{original}");
    let edited = original.replace("title: Peer\n", "title: Pending\n");
    fs::write(path(trail, &peer.key), &edited).unwrap();

    let run = run_while_write_locked(trail, &["task", "show", &split.parent.id]);

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.contains("Rule conflicts:"), "{}", run.stdout);
    assert_eq!(tip(trail), before);
    assert_eq!(rendered_task(trail, &peer.key), edited);
}

#[test]
fn history_does_not_check_an_edited_workflow_conflict_peer() {
    let split = SplitParent::new();
    let trail = &split.open;
    trail.ok(&["sync", "--push"]);
    let before = tip(trail);
    let edited = split.edit_parent_open();

    let run = run_while_write_locked(trail, &["task", "history", &split.child.id]);

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(tip(trail), before);
    assert_eq!(rendered_task(trail, &split.parent.key), edited);
}
