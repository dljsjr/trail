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
        let merge = matches!(kind, OpKind::Conflict | OpKind::Resolve);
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
fn a_rendered_task_shows_the_conflict_instead_of_the_projected_field() {
    let trail = repo();
    let (task, _) = priority_conflict(&trail);
    trail.ok(&["project", "create", "OPS", "--name", "Operations"]);
    let path = trail.dir.join(format!(".trail/tasks/APP/{}.md", task.key));
    let page = std::fs::read_to_string(path).unwrap();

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
