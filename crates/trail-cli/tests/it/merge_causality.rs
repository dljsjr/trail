use std::collections::BTreeSet;

use serde_json::{Value, json};
use trail_id::{EntityId, OpId};
use trail_op::{EntityType, OpKind, Record};
use trail_store::Store;

use crate::{Trail, sync::bare_remote};

const DATA: &str = "refs/trail/data";

struct Clones {
    a: Trail,
    b: Trail,
    c: Trail,
    task: EntityId,
    create: OpId,
}

impl Clones {
    fn new() -> Self {
        let a = Trail::initialized();
        let origin = bare_remote(&a, "origin");
        a.ok(&["project", "create", "APP", "--name", "App"]);
        let task = a.json(&["task", "create", "-p", "APP", "-t", "T"])["id"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        let create = records(&a, task).first().unwrap().id();
        a.ok(&["sync", "--push"]);
        let [b, c] = [(); 2].map(|()| {
            let trail = Trail::default();
            trail.git(&["remote", "add", "origin", origin.to_str().unwrap()]);
            trail.ok(&["sync"]);
            trail
        });
        Self {
            a,
            b,
            c,
            task,
            create,
        }
    }

    fn change(&self, trail: &Trail, title: &str) -> OpId {
        trail.ok(&["task", "update", &self.task.to_string(), "--title", title]);
        records(trail, self.task).last().unwrap().id()
    }

    fn show(&self, trail: &Trail) -> Value {
        trail.json(&["task", "show", &self.task.to_string()])
    }

    /// A and B write without seeing each other; C sees A but not B.
    fn stagger(&self, a: &str, b: &str) -> (String, OpId) {
        let b = self.change(&self.b, b);
        self.change(&self.a, a);
        let base = self.a.git(&["rev-parse", DATA]);
        self.a.ok(&["sync", "--push"]);
        self.c.ok(&["sync"]);
        self.b.ok(&["sync", "--push"]);
        (base, b)
    }
}

fn records(trail: &Trail, task: EntityId) -> Vec<Record> {
    Store::open(trail.backend())
        .unwrap()
        .snapshot()
        .unwrap()
        .log(EntityType::Task, task)
        .unwrap()
        .unwrap()
        .into_parts()
        .1
        .into_vec()
}

fn payload(record: &Record) -> Value {
    let stored: Value = serde_json::from_slice(record.as_bytes()).unwrap();
    stored["payload"].clone()
}

fn assert_conflict(record: &Record, task: EntityId, base: OpId, heads: &[OpId]) {
    assert_eq!(record.operation().kind(), &OpKind::Conflict);
    assert_eq!(
        record.operation().origin().source(),
        trail_op::Source::Merge
    );
    let parents: BTreeSet<_> = heads.iter().copied().collect();
    assert_eq!(
        payload(record),
        json!({
            "kind": "concurrent",
            "metadata": {"base": base.to_string()},
            "parents": parents.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "targets": [{"entity": task.to_string(), "part": "field:title"}],
        })
    );
    assert!(record.resolves().is_empty());
}

fn assert_base(trail: &Trail, expected: &str) {
    assert_eq!(
        trail.git(&["merge-base", "refs/trail/data^1", "refs/trail/data^2"]),
        expected
    );
}

// These conflict shapes were observed with `trail task show` and the log at
// `git ls-tree -r refs/trail/data` on 984cdb33. Compare to the fixture's own
// recorded IDs, since a new create or edit draws a fresh nonce.
#[test]
fn a_stale_write_of_the_same_value_is_not_ordered_after_the_git_merge_base() {
    let clones = Clones::new();
    let (git_base, stale) = clones.stagger("X", "X");
    let latest = clones.change(&clones.c, "Y");

    clones.c.ok(&["sync"]);

    assert_base(&clones.c, &git_base);
    let log = records(&clones.c, clones.task);
    assert_eq!(log.len(), 5);
    assert_conflict(
        log.last().unwrap(),
        clones.task,
        clones.create,
        &[stale, latest],
    );
    let shown = clones.show(&clones.c);
    let [conflict] = shown["conflicts"].as_array().unwrap().as_slice() else {
        panic!("expected one conflict: {shown}");
    };
    assert_eq!(conflict["base"], "T");
    let sides: BTreeSet<_> = conflict["sides"]
        .as_array()
        .unwrap()
        .iter()
        .map(|side| side["value"].as_str().unwrap())
        .collect();
    assert_eq!(sides, ["X", "Y"].into());
}

#[test]
fn reverting_to_the_causal_base_clears_the_stale_conflict() {
    let clones = Clones::new();
    let (git_base, _) = clones.stagger("A", "B");
    let old_conflict = records(&clones.b, clones.task).last().unwrap().id();
    clones.change(&clones.c, "T");

    clones.c.ok(&["sync"]);

    assert_base(&clones.c, &git_base);
    let log = records(&clones.c, clones.task);
    assert_eq!(log.len(), 6);
    let last = log.last().unwrap();
    assert_eq!(last.operation().kind(), &OpKind::SetField);
    assert_eq!(last.operation().origin().source(), trail_op::Source::Merge);
    assert_eq!(payload(last), json!({"field": "title", "value": "B"}));
    assert_eq!(last.resolves(), [old_conflict]);
    let shown = clones.show(&clones.c);
    assert_eq!(shown["title"], "B");
    assert_eq!(shown["conflicts"], json!([]));
}

#[test]
fn a_change_held_by_both_tips_can_still_be_a_third_head() {
    let clones = Clones::new();
    let b = clones.change(&clones.b, "B");
    let c = clones.change(&clones.c, "C");
    let a = clones.change(&clones.a, "A");
    let git_base = clones.a.git(&["rev-parse", DATA]);
    clones.a.ok(&["sync", "--push"]);
    clones.b.ok(&["sync"]);
    clones.c.ok(&["sync", "--push"]);

    clones.b.ok(&["sync"]);

    assert_base(&clones.b, &git_base);
    let log = records(&clones.b, clones.task);
    assert_eq!(log.len(), 7);
    let both_sides = log
        .iter()
        .find(|record| {
            payload(record)["parents"]
                .as_array()
                .is_some_and(|parents| parents.len() == 3)
        })
        .unwrap();
    assert_conflict(both_sides, clones.task, clones.create, &[a, b, c]);
    let shown = clones.show(&clones.b);
    let [conflict] = shown["conflicts"].as_array().unwrap().as_slice() else {
        panic!("expected one conflicted part: {shown}");
    };
    assert_eq!(conflict["ids"].as_array().unwrap().len(), 3);
    assert_eq!(conflict["base"], "T");
    let sides: BTreeSet<_> = conflict["sides"]
        .as_array()
        .unwrap()
        .iter()
        .map(|side| side["value"].as_str().unwrap())
        .collect();
    assert_eq!(sides, ["A", "B", "C"].into());
}
