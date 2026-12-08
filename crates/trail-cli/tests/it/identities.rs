use serde_json::json;
use trail_op::{
    Author, CanonicalObject, EntityType, OpKind, Operation, OperationData, Origin, Subject,
};
use trail_testkit::append_records;

use crate::Trail;

/// A repository whose own identity shares its name with an alias of a second
/// one, and a task that the first one reported.
struct SharedName {
    trail: Trail,
    key: String,
    reporter: String,
    name: String,
}

fn shared_name() -> SharedName {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let created = trail.json(&["task", "create", "-p", "APP", "-t", "First"]);
    let key = created["key"].as_str().unwrap().to_owned();
    let reporter = created["reporter"]["id"].as_str().unwrap().to_owned();
    let name = created["reporter"]["name"].as_str().unwrap().to_owned();
    let payload = json!({"fields": {"aliases": [name], "name": "Importer"}}).to_string();
    let other = Operation::new(
        EntityType::Identity,
        OpKind::Create,
        Subject::Create,
        Origin::Command {
            nonce: trail_nonce::Nonce::generate().unwrap(),
            author: Author::Identity(reporter.parse().unwrap()),
        },
        OperationData {
            lamport: trail_op::SpecInt::ONE,
            resolves: Default::default(),
            ts: 1_796_000_000_000_u64.try_into().unwrap(),
            payload: CanonicalObject::from_bytes(payload.as_bytes()).unwrap(),
        },
    )
    .unwrap()
    .encode()
    .unwrap();
    append_records(|| trail.backend(), &[other]);
    // A write brings the task files up to date.
    trail.ok(&["project", "create", "OPS", "--name", "Operations"]);
    SharedName {
        trail,
        key,
        reporter,
        name,
    }
}

impl SharedName {
    fn path(&self) -> std::path::PathBuf {
        self.trail
            .dir
            .join(format!(".trail/tasks/APP/{}.md", self.key))
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.path()).unwrap()
    }

    fn edit(&self, from: &str, to: &str) {
        let file = self.file();
        assert!(file.contains(from), "{file}");
        std::fs::write(self.path(), file.replace(from, to)).unwrap();
    }

    /// The name that `task show` gives the reporter.
    fn label(&self) -> String {
        let shown = self.trail.json(&["task", "show", &self.key]);
        shown["reporter"]["name"].as_str().unwrap().to_owned()
    }
}

#[test]
fn task_show_uses_bare_names_for_unambiguous_identities() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let task = trail.json(&["task", "create", "-p", "APP", "-t", "First"]);
    let key = task["key"].as_str().unwrap();

    let text = trail.ok(&["task", "show", key]);

    assert!(text.contains("\nAssignee:   UNASSIGNED\n"), "{text}");
    assert!(text.contains("\nReporter:   Test User\n"), "{text}");
}

#[test]
fn a_name_that_another_identity_has_as_an_alias_is_shown_and_written_with_an_id_prefix() {
    let shared = shared_name();

    let label = format!("{} ({})", shared.name, &shared.reporter[..4]);

    let shown = shared.trail.json(&["task", "show", &shared.key]);
    let listed = shared.trail.json(&["task", "list"]);
    let reporter = json!({"id": shared.reporter, "name": label});
    assert_eq!(shown["reporter"], reporter);
    assert_eq!(listed[0]["reporter"], reporter);
    let text = shared.trail.ok(&["task", "show", &shared.key]);
    assert!(text.contains(&format!("\nReporter:   {label}\n")), "{text}");
    assert!(
        shared.file().contains(&format!("\nreporter: {label}\n")),
        "{}",
        shared.file()
    );
}

#[test]
fn a_written_label_reads_back_as_its_identity() {
    let shared = shared_name();
    let label = shared.label();

    shared.edit("title: First\n", "title: Second\n");
    shared.edit("assignee: UNASSIGNED\n", &format!("assignee: {label}\n"));
    let shown = shared.trail.json(&["task", "show", &shared.key]);

    assert_eq!(shown["title"], "Second");
    assert_eq!(shown["assignee"]["id"], shared.reporter);
    assert_eq!(shown["reporter"]["id"], shared.reporter);
}

#[test]
fn the_name_none_is_not_an_unassign_command() {
    let trail = Trail::initialized();
    trail.git(&["config", "user.name", "none"]);
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let task = trail.json(&["task", "create", "-p", "APP", "-t", "Test"]);
    let key = task["key"].as_str().unwrap();

    let assigned = trail.json(&["task", "update", key, "--assignee", "none"]);

    assert_eq!(assigned["assignee"], task["reporter"]);
    assert_eq!(assigned["assignee"]["name"], "none");
}

#[test]
fn a_real_user_named_unassigned_is_distinct_and_the_bare_name_is_ambiguous() {
    let trail = Trail::initialized();
    trail.git(&["config", "user.name", "UNASSIGNED"]);
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let task = trail.json(&["task", "create", "-p", "APP", "-t", "Test"]);
    let key = task["key"].as_str().unwrap();
    let label = |field: &str| task[field]["name"].as_str().unwrap();
    for field in ["reporter", "assignee"] {
        let id = task[field]["id"].as_str().unwrap();
        assert_eq!(label(field), format!("UNASSIGNED ({})", &id[..4]));
    }
    assert_ne!(task["reporter"]["id"], task["assignee"]["id"]);

    let ambiguous = trail.run(&["task", "update", key, "--assignee", "UNASSIGNED"]);
    assert_eq!(ambiguous.code, 1);
    assert!(
        ambiguous
            .stderr
            .starts_with("Error: More than one identity matches `UNASSIGNED`\n")
    );
    for field in ["reporter", "assignee"] {
        assert!(
            ambiguous
                .stderr
                .contains(&format!("\n  {}\n", label(field))),
            "{}",
            ambiguous.stderr
        );
    }
    let assigned = trail.json(&["task", "update", key, "--assignee", label("reporter")]);
    assert_eq!(assigned["assignee"], task["reporter"]);
    let unassigned = trail.json(&["task", "update", key, "--unassign"]);
    assert_eq!(unassigned["assignee"], task["assignee"]);
}

#[test]
fn ambiguous_identity_edits_list_the_same_candidates_as_the_assignee_flag() {
    let shared = shared_name();
    let reporter_label = shared.label();
    let flag = shared
        .trail
        .run(&["task", "update", &shared.key, "--assignee", &shared.name]);
    let (_, candidates) = flag
        .stderr
        .split_once("Hint: Use one of these identity labels:\n")
        .unwrap();
    assert!(
        candidates
            .lines()
            .any(|line| line == format!("  {reporter_label}"))
    );
    assert!(candidates.lines().any(|line| line == "  Importer"));
    let hint = format!("Hint: Use one of these identity labels:\n{candidates}");

    for (field, old_label) in [
        ("assignee", "UNASSIGNED"),
        ("reporter", reporter_label.as_str()),
    ] {
        shared.edit(
            &format!("{field}: {old_label}\n"),
            &format!("{field}: {}\n", shared.name),
        );
        let run = shared.trail.run(&["task", "show", &shared.key]);

        assert_eq!(run.code, 1, "{}", run.stdout);
        assert!(
            run.stderr.contains(&format!(
                "Caused by: More than one identity matches `{}`\n",
                shared.name
            )),
            "{}",
            run.stderr
        );
        assert!(run.stderr.contains(&hint), "{field}: {}", run.stderr);
    }
}
