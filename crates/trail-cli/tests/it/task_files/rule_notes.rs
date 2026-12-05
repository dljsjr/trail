use std::fs;

use crate::{Trail, sync::bare_remote};

use super::task_file;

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
}

fn rendered_task(trail: &Trail, key: &str) -> String {
    fs::read_to_string(trail.dir.join(format!(".trail/tasks/APP/{key}.md"))).unwrap()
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
