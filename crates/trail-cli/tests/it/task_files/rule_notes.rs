use std::{fs, path::PathBuf};

use crate::{
    Trail,
    conflicts::{edit_markdown, show_markdown},
    sync::bare_remote,
};

use super::run_while_write_locked;

struct SplitParent {
    closed: Trail,
    open: Trail,
    remote: PathBuf,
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
        let closed = Trail::initialized();
        closed.ok(&["project", "create", "APP", "--name", "App"]);
        let parent =
            TaskName::from_reply(&closed.json(&["task", "create", "-p", "APP", "-t", "Parent"]));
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
            remote,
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

    fn markdown(&self, checkout: &Trail) -> [String; 2] {
        [&self.parent.key, &self.child.key].map(|key| show_markdown(checkout, key))
    }
}

fn repair_parent(original: &str) -> String {
    assert!(original.contains("status: COMPLETE\n"), "{original}");
    original
        .replace("resolution: DONE\n", "")
        .replace("status: COMPLETE\n", "status: IN PROGRESS\n")
}

fn write_old_task_file(trail: &Trail, key: &str, contents: &str) -> PathBuf {
    let directory = trail.dir.join(".trail/tasks/APP");
    fs::create_dir_all(&directory).unwrap();
    let path = directory.join(format!("{key}.md"));
    fs::write(&path, contents).unwrap();
    path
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
fn md_show_displays_the_rule_note_after_divergent_sync_without_history_changes() {
    let split = SplitParent::new();
    let child_history = operation_ids(&split.open, &split.child);
    let parent_history = operation_ids(&split.closed, &split.parent);
    let note = split.note();
    assert!(!show_markdown(&split.open, &split.child.key).contains(&note));

    assert_eq!(split.open.json(&["sync", "--push"])["integrated"], 1);

    for key in [&split.parent.key, &split.child.key] {
        let markdown = show_markdown(&split.open, key);
        let frontmatter = markdown.split("---\n").nth(1).unwrap();
        assert!(
            frontmatter
                .lines()
                .any(|line| line.starts_with('#') && line.contains(&note)),
            "missing rule note on {key}:\n{markdown}"
        );
    }
    assert_eq!(operation_ids(&split.open, &split.child), child_history);
    assert_eq!(operation_ids(&split.open, &split.parent), parent_history);
}

#[test]
fn search_matches_text_only_in_a_rule_note() {
    let split = SplitParent::new();
    split.open.ok(&["sync", "--push"]);
    let plain = split.open.run(&["task", "list", "-f", "json"]);
    assert_eq!(plain.code, 0);
    assert_eq!(plain.stderr, "");

    let found = split.open.run(&[
        "task",
        "list",
        "-f",
        "json",
        "--regex",
        "-q",
        "while subtask",
    ]);

    assert_eq!(found.code, 0);
    assert_eq!(found.stderr, "");
    assert_eq!(found.stdout, plain.stdout);
    assert!(found.stdout.contains(&split.parent.id));
    assert!(found.stdout.contains(&split.child.id));
}

#[test]
fn editing_the_parent_clears_both_rule_notes_without_changing_the_child_history() {
    let split = SplitParent::new();
    split.open.ok(&["sync", "--push"]);
    let child_history = operation_ids(&split.open, &split.child);
    let note = split.note();
    assert!(
        split
            .markdown(&split.open)
            .iter()
            .all(|doc| doc.contains(&note))
    );

    edit_markdown(&split.open, &split.parent.key, repair_parent);

    let child = split.open.json(&["task", "show", &split.child.id]);
    assert_eq!(child["rule_conflicts"], serde_json::json!([]));
    assert!(
        split
            .markdown(&split.open)
            .iter()
            .all(|doc| !doc.contains(&note))
    );
    assert_eq!(operation_ids(&split.open, &split.child), child_history);
}

#[test]
fn showing_a_conflicted_task_leaves_an_old_file_for_an_ordinary_relation_peer_alone() {
    let split = SplitParent::new();
    let trail = &split.open;
    trail.ok(&["sync", "--push"]);
    let peer = TaskName::from_reply(&trail.json(&["task", "create", "-p", "APP", "-t", "Peer"]));
    trail.ok(&["task", "update", &split.parent.id, "--related", &peer.id]);
    let before = tip(trail);
    let original = show_markdown(trail, &peer.key);
    assert!(original.contains("title: Peer\n"), "{original}");
    let edited = original.replace("title: Peer\n", "title: Pending\n");
    let path = write_old_task_file(trail, &peer.key, &edited);

    trail.ok(&["task", "show", &split.parent.id]);
    let run = run_while_write_locked(trail, || trail.run(&["task", "show", &split.parent.id]));

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.contains("Rule conflicts:"), "{}", run.stdout);
    assert_eq!(tip(trail), before);
    assert_eq!(fs::read_to_string(path).unwrap(), edited);
}

#[test]
fn history_leaves_an_old_file_for_a_workflow_conflict_peer_alone() {
    let split = SplitParent::new();
    let trail = &split.open;
    trail.ok(&["sync", "--push"]);
    let before = tip(trail);
    let edited = repair_parent(&show_markdown(trail, &split.parent.key));
    let path = write_old_task_file(trail, &split.parent.key, &edited);

    let run = run_while_write_locked(trail, || trail.run(&["task", "history", &split.child.id]));

    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(tip(trail), before);
    assert_eq!(fs::read_to_string(path).unwrap(), edited);
}

#[test]
fn removing_or_editing_a_generated_note_does_not_record_or_repair_anything() {
    let split = SplitParent::new();
    let trail = &split.open;
    trail.ok(&["sync", "--push"]);
    let before = tip(trail);
    let markdown = split.markdown(trail);
    let child = &markdown[1];
    let note = split.note();
    let line = child
        .lines()
        .find(|line| line.starts_with('#') && line.contains(&note))
        .unwrap();

    for replacement in ["", "# Edited rule note\n"] {
        let edited = child.replacen(&format!("{line}\n"), replacement, 1);
        assert_ne!(&edited, child);
        edit_markdown(trail, &split.child.key, |draft| {
            assert_eq!(draft, child);
            edited
        });

        let shown = trail.json(&["task", "show", &split.parent.id]);

        assert_eq!(shown["rule_conflicts"].as_array().unwrap().len(), 1);
        assert_eq!(tip(trail), before);
        assert_eq!(split.markdown(trail), markdown);
    }
}

#[test]
fn adoption_and_fast_forward_show_the_same_annotated_markdown() {
    let split = SplitParent::new();
    split.open.ok(&["sync", "--push"]);
    let expected = split.markdown(&split.open);
    let note = split.note();
    assert!(expected.iter().all(|file| file.contains(&note)));
    let fresh = Trail::default();
    fresh.git(&["remote", "add", "origin", split.remote.to_str().unwrap()]);

    assert_eq!(fresh.json(&["sync"])["joined"], true);
    assert_eq!(split.closed.json(&["sync"])["integrated"], 1);

    for checkout in [&fresh, &split.closed] {
        assert_eq!(tip(checkout), tip(&split.open));
        assert_eq!(split.markdown(checkout), expected);
    }
}

#[test]
fn fast_forwarding_a_repair_clears_the_note_on_a_task_with_unchanged_history() {
    let split = SplitParent::new();
    split.open.ok(&["sync", "--push"]);
    split.closed.ok(&["sync"]);
    let child_history = operation_ids(&split.closed, &split.child);
    let note = split.note();
    assert!(
        split
            .markdown(&split.closed)
            .iter()
            .all(|doc| doc.contains(&note))
    );
    split.open.ok(&["task", "reopen", &split.parent.id]);
    split.open.ok(&["sync", "--push"]);

    assert_eq!(split.closed.json(&["sync"])["integrated"], 1);

    let markdown = split.markdown(&split.closed);
    assert!(markdown.iter().all(|doc| !doc.contains(&note)));
    assert_eq!(markdown, split.markdown(&split.open));
    assert_eq!(operation_ids(&split.closed, &split.child), child_history);
}

#[test]
fn bare_search_matches_the_same_rule_note_without_task_files() {
    let split = SplitParent::new();
    split.open.ok(&["sync", "--push"]);

    let run = split.closed.run_in(
        &split.remote,
        &[
            "-f",
            "json",
            "task",
            "list",
            "--regex",
            "--search",
            r"(?m)^# Task .* is complete while subtask .* is open\.$",
        ],
    );

    assert_eq!(run.code, 0, "{}", run.stderr);
    let rows: Vec<serde_json::Value> = serde_json::from_str(&run.stdout).unwrap();
    let mut found: Vec<_> = rows.iter().map(|row| row["id"].as_str().unwrap()).collect();
    found.sort_unstable();
    let mut expected = [split.parent.id.as_str(), split.child.id.as_str()];
    expected.sort_unstable();
    assert_eq!(found, expected);

    split.open.ok(&["md", "show", &split.parent.key]);
    let tree = split.open.git(&["rev-parse", "refs/trail/data:task"]);
    let _hidden = crate::cache_refresh::HiddenObject::by_id(&split.open, &tree);
    let children = split.open.json(&[
        "task",
        "list",
        "--parent",
        &split.parent.id,
        "--regex",
        "--search",
        r"(?m)^# Task .* is complete while subtask .* is open\.$",
    ]);
    assert_eq!(children.as_array().unwrap().len(), 1);
    assert_eq!(children[0]["id"], split.child.id);
}
