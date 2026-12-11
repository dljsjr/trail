use trail_id::EntityId;
use trail_jcs::Value;
use trail_nonce::Nonce;
use trail_op::{Author, EntityType, OpKind, Operation, OperationData, Origin, Record, Subject};
use trail_payload::{Payload, Relation, encode_create, encode_relation, encode_set_field};
use trail_schema::fields;
use trail_testkit::append_records;

use crate::{
    Trail,
    sync::{bare_remote, new_task},
};

fn missing() -> EntityId {
    EntityId::from_bytes([0; 32])
}

struct Task {
    id: EntityId,
    author: EntityId,
    create: Record,
}

impl Task {
    fn read(trail: &Trail, key: &str) -> Self {
        let task = trail.json(&["task", "show", key]);
        let id = task["id"].as_str().unwrap().parse().unwrap();
        let author = task["reporter"]["id"].as_str().unwrap().parse().unwrap();
        let store = trail_store::Store::open(trail.backend()).unwrap();
        let create = store
            .snapshot()
            .unwrap()
            .log(EntityType::Task, id)
            .unwrap()
            .unwrap()
            .records()
            .first()
            .clone();
        Self { id, author, create }
    }

    fn add_peer(&self, relation: &str, peer: EntityId, lamport: u64) -> Record {
        let payload = encode_relation(Relation {
            relation: relation.parse().unwrap(),
            peer,
        })
        .unwrap();
        self.change(OpKind::AddRelation, payload, self.author, lamport)
    }

    fn set_identity(&self, field: trail_payload::FieldName, id: EntityId, lamport: u64) -> Record {
        self.change(
            OpKind::SetField,
            encode_set_field(field, Value::String(id.to_string())).unwrap(),
            self.author,
            lamport,
        )
    }

    fn change(
        &self,
        op: OpKind,
        payload: trail_op::CanonicalObject,
        author: EntityId,
        lamport: u64,
    ) -> Record {
        record(Subject::Change(self.id), op, payload, author, lamport)
    }

    fn placement(&self, modify: impl FnOnce(&mut trail_payload::Placement)) -> Record {
        let Payload::Create(mut create) = trail_payload::decode(self.create.operation()).unwrap()
        else {
            panic!("expected create")
        };
        modify(create.placement.as_mut().unwrap());
        record(
            Subject::Create,
            OpKind::Create,
            encode_create(create).unwrap(),
            self.author,
            1,
        )
    }
}

fn record(
    subject: Subject,
    op: OpKind,
    payload: trail_op::CanonicalObject,
    author: EntityId,
    lamport: u64,
) -> Record {
    Operation::new(
        EntityType::Task,
        op,
        subject,
        Origin::Command {
            nonce: Nonce::generate().unwrap(),
            author: Author::Identity(author),
        },
        OperationData {
            lamport: lamport.try_into().unwrap(),
            ts: 1_u64.try_into().unwrap(),
            resolves: Default::default(),
            payload,
        },
    )
    .unwrap()
    .encode()
    .unwrap()
}

#[test]
fn sync_accepts_a_missing_reference_in_incoming_and_local_history() {
    for scenario in ["join", "fast-forward", "merge"] {
        let seed = Trail::initialized();
        let upstream = bare_remote(&seed, "origin");
        let key = new_task(&seed, "First");
        let task = Task::read(&seed, &key);
        seed.ok(&["sync", "--push"]);
        let local = Trail::default();
        local.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
        let task_file = local.dir.join(format!(".trail/tasks/APP/{key}.md"));
        if scenario != "join" {
            local.ok(&["sync"]);
        }
        if scenario == "merge" {
            local.ok(&[
                "task",
                "update",
                &key,
                "--assignee",
                &task.author.to_string(),
            ]);
        }
        let refs = || {
            local.git(&[
                "for-each-ref",
                "--format=%(refname) %(objectname)",
                "refs/trail/",
            ])
        };
        let before = refs();
        let file_before = b"An old task file";
        std::fs::create_dir_all(task_file.parent().unwrap()).unwrap();
        std::fs::write(&task_file, file_before).unwrap();
        append_records(
            || seed.backend(),
            &[task.set_identity(fields::ASSIGNEE, missing(), 2)],
        );
        seed.git(&["push", "origin", "refs/trail/data"]);

        local.ok(&["sync", "--push"]);
        assert_ne!(refs(), before, "{scenario}");
        let shown = local.json(&["task", "show", &key]);
        if scenario == "merge" {
            assert_eq!(shown["conflicts"][0]["part"], "field:assignee");
            assert!(
                shown["conflicts"][0]["sides"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|side| { side["value"]["id"] == missing().to_string() })
            );
        } else {
            assert_eq!(
                shown["rule_conflicts"],
                serde_json::json!([
                    {"kind":"missing_reference", "task":key, "reference":"assignee", "target":missing().to_string()}
                ])
            );
        }
        local.ok(&["sync"]);
        assert_eq!(
            std::fs::read(&task_file).unwrap(),
            file_before,
            "{scenario}"
        );
    }
}

#[test]
fn a_fast_forward_can_remove_an_identity_referenced_by_an_unchanged_log() {
    use trail_backend_gix::{Commit, CommitMeta};
    let seed = Trail::initialized();
    let upstream = bare_remote(&seed, "origin");
    let key = new_task(&seed, "First");
    let task = Task::read(&seed, &key);
    seed.ok(&["sync", "--push"]);
    let local = Trail::default();
    local.git(&["remote", "add", "origin", upstream.to_str().unwrap()]);
    local.ok(&["sync"]);
    let incoming = {
        let git = seed.backend();
        let lock = git.lock(|_| {}).unwrap();
        let old = git.tip().unwrap().unwrap();
        let mut entries = git.tree(git.commit(old).unwrap().tree).unwrap();
        entries.retain(|entry| entry.name != b"identity");
        let tree = git.write_tree(&lock, entries).unwrap();
        git.write_commit(
            &lock,
            Commit {
                tree,
                parents: vec![old],
            },
            &CommitMeta {
                name: "Test User",
                email: "test@example.com",
                seconds: 1,
                message: "Remove referenced identity directory",
            },
        )
        .unwrap()
    };
    seed.git(&["push", "origin", &format!("{incoming}:refs/trail/data")]);

    local.ok(&["sync"]);

    assert_eq!(
        local.git(&["rev-parse", "refs/trail/data"]),
        incoming.to_string()
    );
    let shown = local.json(&["task", "show", &key]);
    assert_eq!(
        shown["rule_conflicts"],
        serde_json::json!([
            {"kind":"missing_reference", "task":key, "reference":"reporter", "target":task.author.to_string()}
        ])
    );
}

#[test]
fn a_missing_parent_does_not_stop_an_edit() {
    let trail = Trail::initialized();
    let key = new_task(&trail, "First");
    let task = Task::read(&trail, &key);
    let create = task.placement(|placement| placement.parent = Some(missing()));
    let id = create.entity().to_string();
    append_records(|| trail.backend(), &[create]);

    let updated = trail.json(&["task", "update", &id, "--title", "Edited"]);
    assert_eq!(updated["title"], "Edited");
    assert_eq!(updated["parent"], missing().to_string());
}

#[test]
fn a_missing_blocker_does_not_stop_review() {
    let trail = Trail::initialized();
    let key = new_task(&trail, "First");
    trail.ok(&["task", "pickup", &key]);
    let task = Task::read(&trail, &key);
    append_records(
        || trail.backend(),
        &[task.add_peer("blocked_by", missing(), 100)],
    );

    let updated = trail.json(&["task", "update", &key, "--status", "NEEDS REVIEW"]);
    assert_eq!(updated["status"], "NEEDS REVIEW");
    assert_eq!(
        updated["blocked_by"],
        serde_json::json!([missing().to_string()])
    );
}

#[test]
fn update_and_markdown_edit_can_remove_a_missing_relation_peer() {
    let trail = Trail::initialized();
    let key = new_task(&trail, "First");
    let task = Task::read(&trail, &key);
    for (lamport, markdown) in [(2, false), (4, true)] {
        append_records(
            || trail.backend(),
            &[task.add_peer("blocked_by", missing(), lamport)],
        );
        assert_eq!(
            trail.json(&["task", "show", &key])["rule_conflicts"][0]["reference"],
            "blocked_by"
        );
        if markdown {
            let draft = trail.ok(&["md", "show", &key]);
            let link = format!("blocked_by:\n  - \"{}\"\n", missing());
            assert!(draft.contains(&link), "{draft}");
            let edited = crate::task_files::edit_to(&trail, &key, &draft.replace(&link, ""));
            assert_eq!(edited.code, 0, "{}", edited.stderr);
        } else {
            trail.ok(&["task", "update", &key, "--blocked-by", ""]);
        }
        let shown = trail.json(&["task", "show", &key]);
        assert_eq!(shown["blocked_by"], serde_json::json!([]));
        assert_eq!(shown["rule_conflicts"], serde_json::json!([]));
    }
}

#[test]
fn a_missing_dependency_does_not_stop_adding_an_incoming_link() {
    let trail = Trail::initialized();
    let first = new_task(&trail, "First");
    let second = trail.json(&["task", "create", "-p", "APP", "-t", "Second"]);
    let second = second["key"].as_str().unwrap();
    let first_task = Task::read(&trail, &first);
    append_records(
        || trail.backend(),
        &[first_task.add_peer("depends_on", missing(), 2)],
    );

    let updated = trail.json(&["task", "update", second, "--depends-on", &first]);
    assert_eq!(updated["depends_on"], serde_json::json!([first]));
}

#[test]
fn a_task_warns_about_each_current_missing_reference_even_if_the_wrong_type_exists() {
    let trail = Trail::initialized();
    let key = new_task(&trail, "First");
    let task = Task::read(&trail, &key);
    let identity = task.author;
    let create = task.placement(|placement| placement.parent = Some(identity));
    let task = Task {
        id: create.entity(),
        author: identity,
        create,
    };
    append_records(
        || trail.backend(),
        &[
            task.create.clone(),
            task.set_identity(fields::ASSIGNEE, missing(), 2),
            task.set_identity(fields::REPORTER, task.id, 3),
            task.add_peer("related", identity, 4),
        ],
    );

    let id = task.id.to_string();
    let identity = identity.to_string();
    for _ in 0..2 {
        let shown = trail.json(&["task", "show", &id]);
        let key = shown["key"].as_str().unwrap();
        let missing = missing().to_string();
        assert_eq!(shown["parent"], identity);
        assert_eq!(shown["related"], serde_json::json!([identity]));
        assert_eq!(shown["assignee"], serde_json::json!({"id": missing}));
        assert_eq!(shown["reporter"], serde_json::json!({"id": id}));
        assert_eq!(
            shown["rule_conflicts"],
            serde_json::json!([
                {"kind":"missing_reference", "task":key, "reference":"assignee", "target":missing},
                {"kind":"missing_reference", "task":key, "reference":"parent", "target":identity},
                {"kind":"missing_reference", "task":key, "reference":"related", "target":identity},
                {"kind":"missing_reference", "task":key, "reference":"reporter", "target":id},
            ])
        );
    }
    assert_eq!(
        trail.json(&["task", "show", &key])["rule_conflicts"],
        serde_json::json!([])
    );
}
