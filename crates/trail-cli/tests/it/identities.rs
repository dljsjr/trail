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
            nonce: trail_nonce::Nonce::generate(),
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
fn a_name_that_another_identity_has_as_an_alias_is_shown_and_written_with_an_id_prefix() {
    let shared = shared_name();

    let label = format!("{} ({})", shared.name, &shared.reporter[..4]);

    assert_eq!(shared.label(), label);
    let text = shared.trail.ok(&["task", "show", &shared.key]);
    assert!(
        text.contains(&format!("{label} ({})", shared.reporter)),
        "{text}"
    );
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
fn a_name_that_two_identities_answer_to_is_refused_in_a_task_file() {
    let shared = shared_name();

    shared.edit(
        "assignee: UNASSIGNED\n",
        &format!("assignee: {}\n", shared.name),
    );
    let run = shared.trail.run(&["task", "show", &shared.key]);

    assert_eq!(run.code, 1, "{}", run.stdout);
    assert!(
        run.stderr.contains(&format!(
            "Caused by: More than one identity matches `{}`",
            shared.name
        )),
        "{}",
        run.stderr
    );
}
