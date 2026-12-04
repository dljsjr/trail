use trail_id::EntityId;
use trail_jcs::Value;
use trail_nonce::Nonce;
use trail_op::{Author, EntityType, OpKind, Operation, OperationData, Origin, Record, Subject};
use trail_payload::{Payload, Relation, encode_create, encode_relation, encode_set_field};
use trail_schema::{UNASSIGNED, fields};
use trail_testkit::append_records;

use crate::{Trail, sync::new_task};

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
            .records
            .remove(0);
        Self { id, author, create }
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
            nonce: Nonce::generate(),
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

fn assert_damage(result: crate::Run, id: EntityId, target: EntityId) {
    assert_eq!(result.code, 1, "{}", result.stdout);
    assert!(result.stdout.is_empty());
    assert!(
        result.stderr.starts_with("Error: Trail data is damaged:"),
        "{}",
        result.stderr
    );
    assert!(result.stderr.contains(&id.to_string()), "{}", result.stderr);
    assert!(
        result.stderr.contains(&target.to_string()),
        "{}",
        result.stderr
    );
}

#[test]
fn an_old_assignee_that_never_existed_is_damage() {
    let trail = Trail::initialized();
    let key = new_task(&trail, "First");
    let task = Task::read(&trail, &key);
    append_records(
        || trail.backend(),
        &[
            task.set_identity(fields::ASSIGNEE, missing(), 2),
            task.set_identity(fields::ASSIGNEE, UNASSIGNED, 3),
        ],
    );

    assert_damage(trail.run(&["task", "show", &key]), task.id, missing());
}

#[test]
fn a_reference_to_an_entity_of_the_wrong_type_is_damage() {
    for case in [
        "author",
        "reporter",
        "parent",
        "project",
        "add relation",
        "remove relation",
    ] {
        let trail = Trail::initialized();
        let key = new_task(&trail, "First");
        let task = Task::read(&trail, &key);
        let identity_where_a_task_belongs = task.author;
        let task_where_an_identity_belongs = task.id;
        let relation = || {
            encode_relation(Relation {
                relation: "related".parse().unwrap(),
                peer: identity_where_a_task_belongs,
            })
            .unwrap()
        };
        let (damage, target) = match case {
            "author" => (
                task.change(
                    OpKind::SetBody,
                    trail_payload::encode_set_body("Body".into()).unwrap(),
                    task_where_an_identity_belongs,
                    2,
                ),
                task_where_an_identity_belongs,
            ),
            "reporter" => (
                task.set_identity(fields::REPORTER, task_where_an_identity_belongs, 2),
                task_where_an_identity_belongs,
            ),
            "parent" => (
                task.placement(|p| p.parent = Some(identity_where_a_task_belongs)),
                identity_where_a_task_belongs,
            ),
            "project" => (
                task.placement(|p| p.project = identity_where_a_task_belongs),
                identity_where_a_task_belongs,
            ),
            "add relation" => (
                task.change(OpKind::AddRelation, relation(), task.author, 2),
                identity_where_a_task_belongs,
            ),
            "remove relation" => (
                task.change(OpKind::RemoveRelation, relation(), task.author, 2),
                identity_where_a_task_belongs,
            ),
            _ => unreachable!(),
        };
        let id = damage.entity();
        append_records(|| trail.backend(), &[damage]);

        assert_damage(trail.run(&["task", "show", &id.to_string()]), id, target);
    }
}
