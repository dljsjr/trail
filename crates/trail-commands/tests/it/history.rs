use trail_backend::CommitMeta;
use trail_backend_gix::Git;
use trail_commands::{
    Change, ConflictTarget, Content, Detail, Envelope, FieldValue, Label, Session, Set, TargetPart,
    TaskView,
};
use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_keys::ProjectKey;
use trail_nonce::Nonce;
use trail_op::{CanonicalObject, EntityType, OpKind, Operation, Record, Source};
use trail_payload::ConflictKind;
use trail_schema::Schema;
use trail_store::{NewOperation, Store};
use trail_task::{Changes, Draft};
use trail_testkit::{GixFixture, append_records};

use crate::{CloneConfig, project};

const META: CommitMeta<'static> = CommitMeta {
    name: "Test User",
    email: "test@example.com",
    seconds: 100,
    message: "Append test changes",
};

fn session(repo: &GixFixture) -> Session<Git, CloneConfig, ()> {
    let mut session = Session::init(
        repo.open(),
        CloneConfig::default(),
        (),
        Default::default(),
        |_| {},
    )
    .unwrap();
    session.project_create(project("APP")).unwrap();
    session
}

fn draft(title: &str) -> Draft {
    Draft {
        title: title.parse().unwrap(),
        kind: None,
        priority: None,
        body: Some("Text".parse().unwrap()),
    }
}

fn field(name: &str, value: &str) -> Set {
    Set::Field {
        name: name.parse().unwrap(),
        value: FieldValue::Value(Value::String(value.into())),
    }
}

fn envelope(change: &Change) -> &Envelope {
    let Content::Understood { envelope, .. } = &change.content else {
        panic!("expected a change that this build reads: {change:?}");
    };
    envelope
}

fn detail(change: &Change) -> &Detail {
    let Content::Understood { detail, .. } = &change.content else {
        panic!("expected a change that this build reads: {change:?}");
    };
    detail
}

fn sets(change: &Change) -> &[Set] {
    let (Detail::Created(sets) | Detail::Sets(sets)) = detail(change) else {
        panic!("expected a change that sets parts: {change:?}");
    };
    sets
}

/// A record as a merge appends it (storage spec 12.6): no nonce and no author.
fn merge_record(
    entity: EntityId,
    kind: OpKind,
    lamport: u64,
    resolves: Vec<OpId>,
    payload: &str,
) -> Record {
    Operation {
        entity_type: EntityType::Task,
        kind,
        entity: Some(entity),
        lamport,
        resolves,
        nonce: None,
        ts: 1_796_000_000_000,
        author: None,
        source: Source::Merge,
        meta: None,
        payload: CanonicalObject::from_bytes(payload.as_bytes()).unwrap(),
    }
    .encode()
    .unwrap()
}

#[test]
fn lists_a_tasks_changes_in_log_order_with_source_author_and_time() {
    let repo = GixFixture::new();
    let mut session = session(&repo);
    let created = session
        .task_create(&"APP".parse().unwrap(), None, draft("First"))
        .unwrap();
    let task = created.key.parse().unwrap();
    let updated = session
        .task_update(
            &task,
            Changes {
                priority: Some(Schema::format_1().parse_task_priority("HIGH").unwrap()),
                ..Changes::default()
            },
        )
        .unwrap();

    let changes = session.task_history(&task).unwrap();

    let [create, update] = &changes[..] else {
        panic!("expected two changes: {changes:?}");
    };
    let author = created.reporter.clone().unwrap();
    assert_eq!(author.name.as_deref(), Some("Trail User"));
    for (change, op, time) in [
        (create, "create", created.created_at),
        (update, "set_field", updated.updated_at),
    ] {
        assert_eq!(change.op, op);
        assert_eq!(envelope(change).source, Source::Command);
        assert_eq!(envelope(change).author.as_ref(), Some(&author));
        assert_eq!(Some(envelope(change).time), time);
    }
    assert_eq!(create.id, created.id.to_string().parse().unwrap());
    assert!(matches!(detail(create), Detail::Created(_)));
    assert_eq!(
        sets(create),
        [
            Set::Placement {
                project: Label {
                    id: created.project.unwrap().id,
                    name: Some("APP".into()),
                },
                kind: "TASK".into(),
                parent: None,
            },
            field("priority", "MEDIUM"),
            Set::Field {
                name: "reporter".parse().unwrap(),
                value: FieldValue::Identity(author),
            },
            field("status", "NOT STARTED"),
            field("title", "First"),
            Set::Body("Text".into()),
        ]
    );
    assert_eq!(sets(update), [field("priority", "HIGH")]);
}

#[test]
fn lists_the_conflict_and_the_resolve_that_a_merge_appended() {
    let repo = GixFixture::new();
    let mut session = session(&repo);
    let created = session
        .task_create(&"APP".parse().unwrap(), None, draft("First"))
        .unwrap();
    let id = created.id;
    let task = created.key.parse().unwrap();
    let base = session.task_history(&task).unwrap()[0].id;
    let target = format!(r#"{{"entity":"{id}","part":"field:priority"}}"#);
    let conflict = merge_record(
        id,
        OpKind::Conflict,
        2,
        vec![],
        &format!(
            r#"{{"kind":"concurrent","metadata":{{"base":"{base}"}},"parents":["{base}"],"targets":[{target}]}}"#
        ),
    );
    let resolve = merge_record(
        id,
        OpKind::Resolve,
        3,
        vec![conflict.id()],
        &format!(r#"{{"parents":["{base}"],"targets":[{target}],"value":"LOW"}}"#),
    );
    append_records(|| repo.open(), &[conflict.clone(), resolve]);

    let changes = session.task_history(&task).unwrap();

    let [_, found, resolved] = &changes[..] else {
        panic!("expected three changes: {changes:?}");
    };
    for (change, op) in [(found, "conflict"), (resolved, "resolve")] {
        assert_eq!(change.op, op);
        assert_eq!(envelope(change).source, Source::Merge);
        assert_eq!(envelope(change).author, None);
    }
    assert_eq!(
        detail(found),
        &Detail::Conflict {
            kind: ConflictKind::Concurrent { base },
            targets: vec![ConflictTarget {
                task: Label {
                    id,
                    name: Some(created.key.clone()),
                },
                part: TargetPart::Field("priority".parse().unwrap()),
            }],
        }
    );
    assert_eq!(found.resolves, []);
    assert_eq!(sets(resolved), [field("priority", "LOW")]);
    assert_eq!(resolved.resolves, [conflict.id()]);
}

/// Appends changes through the store's writer, as a hand edit import does.
fn append(repo: &GixFixture, task: &TaskView, ts: u64, source: Source, changes: &[(OpKind, &str)]) {
    let store = Store::open(repo.open()).unwrap();
    let lock = store.lock(|_| {}).unwrap();
    let mut txn = lock.txn(EntityType::Task).unwrap();
    let ops = changes
        .iter()
        .map(|(kind, payload)| NewOperation {
            entity_type: EntityType::Task,
            kind: kind.clone(),
            payload: CanonicalObject::from_bytes(payload.as_bytes()).unwrap(),
            author: task.reporter.as_ref().map(|reporter| reporter.id),
            source: source.clone(),
            ts,
            resolves: vec![],
            meta: None,
        })
        .collect();
    txn.append(Some(task.id), ops).unwrap();
    txn.commit(&META, &mut ()).unwrap();
}

#[test]
fn names_the_parts_that_body_relation_and_placement_changes_set() {
    let repo = GixFixture::new();
    let mut session = session(&repo);
    let app: ProjectKey = "APP".parse().unwrap();
    let peer = session.task_create(&app, None, draft("Peer")).unwrap();
    let created = session.task_create(&app, None, draft("First")).unwrap();
    let project = created.project.clone().unwrap();
    let relation = format!(r#"{{"peer":"{}","relation":"depends_on"}}"#, peer.id);
    let placement = format!(
        r#"{{"placement":{{"kind":"SUBTASK","parent":"{}","project":"{}"}}}}"#,
        peer.id, project.id
    );
    append(
        &repo,
        &created,
        100,
        Source::ManualEdit,
        &[
            (OpKind::SetBody, r#"{"body":""}"#),
            (OpKind::SetField, r#"{"field":"priority","value":null}"#),
            (OpKind::AddRelation, &relation),
            (OpKind::RemoveRelation, &relation),
            (OpKind::Move, &placement),
        ],
    );

    let changes = session.task_history(&created.key.parse().unwrap()).unwrap();

    let peer = Label {
        id: peer.id,
        name: Some(peer.key),
    };
    let relation = |held| Set::Relation {
        relation: "depends_on".parse().unwrap(),
        peer: peer.clone(),
        held,
    };
    let expected = [
        Set::Body(String::new()),
        Set::Field {
            name: "priority".parse().unwrap(),
            value: FieldValue::Value(Value::Null),
        },
        relation(true),
        relation(false),
        Set::Placement {
            project,
            kind: "SUBTASK".into(),
            parent: Some(peer.clone()),
        },
    ];
    let set: Vec<_> = changes[1..].iter().flat_map(sets).cloned().collect();
    assert_eq!(set, expected);
}

#[test]
fn keeps_each_source_as_stored_and_the_log_order_whatever_the_clock_said() {
    let repo = GixFixture::new();
    let mut session = session(&repo);
    let created = session
        .task_create(&"APP".parse().unwrap(), None, draft("First"))
        .unwrap();
    let title = r#"{"field":"title","value":"Edited by hand"}"#;
    append(
        &repo,
        &created,
        2,
        Source::ManualEdit,
        &[(OpKind::SetField, title)],
    );
    append(
        &repo,
        &created,
        1,
        Source::Other("robot".into()),
        &[(OpKind::SetField, title)],
    );

    let changes = session.task_history(&created.key.parse().unwrap()).unwrap();

    let stored: Vec<_> = changes[1..]
        .iter()
        .map(|change| (envelope(change).source.as_str(), envelope(change).time))
        .collect();
    assert_eq!(stored, [("manual_edit", 2), ("robot", 1)]);
}

#[test]
fn names_every_part_a_conflict_targets_and_lets_a_resolve_close_it_without_a_value() {
    let repo = GixFixture::new();
    let mut session = session(&repo);
    let app: ProjectKey = "APP".parse().unwrap();
    let other = session.task_create(&app, None, draft("Other")).unwrap();
    let created = session.task_create(&app, None, draft("First")).unwrap();
    let (id, peer) = (created.id, other.id);
    let target =
        |entity: EntityId, part: &str| format!(r#"{{"entity":"{entity}","part":"{part}"}}"#);
    let mut targets = [
        target(id, "body"),
        target(id, "placement"),
        target(id, &format!("relation:related:{peer}")),
        target(peer, "field:status"),
    ];
    targets.sort();
    let targets = targets.join(",");
    let base = session.task_history(&created.key.parse().unwrap()).unwrap()[0].id;
    let conflict = merge_record(
        id,
        OpKind::Conflict,
        2,
        vec![],
        &format!(
            r#"{{"kind":"rule","metadata":{{"rule":"open_subtask_of_closed_parent"}},"parents":["{base}"],"targets":[{targets}]}}"#
        ),
    );
    let close = merge_record(
        id,
        OpKind::Resolve,
        3,
        vec![conflict.id()],
        &format!(r#"{{"parents":[],"targets":[{targets}]}}"#),
    );
    append_records(|| repo.open(), &[conflict, close]);

    let changes = session.task_history(&created.key.parse().unwrap()).unwrap();

    let Detail::Conflict { kind, targets } = detail(&changes[1]) else {
        panic!("expected a conflict: {:?}", changes[1]);
    };
    assert_eq!(
        *kind,
        ConflictKind::Rule {
            rule: "open_subtask_of_closed_parent".into()
        }
    );
    let label = |task: &TaskView| Label {
        id: task.id,
        name: Some(task.key.clone()),
    };
    let mut named: Vec<_> = targets
        .iter()
        .map(|target| (target.task.clone(), target.part.clone()))
        .collect();
    named.sort_by_key(|(task, part)| (task.id, format!("{part:?}")));
    let mut expected = vec![
        (label(&created), TargetPart::Body),
        (label(&created), TargetPart::Placement),
        (
            label(&created),
            TargetPart::Relation {
                relation: "related".parse().unwrap(),
                peer: label(&other),
            },
        ),
        (label(&other), TargetPart::Field("status".parse().unwrap())),
    ];
    expected.sort_by_key(|(task, part)| (task.id, format!("{part:?}")));
    assert_eq!(named, expected);
    assert_eq!(sets(&changes[2]), []);
    assert_eq!(changes[2].resolves, [changes[1].id]);
}

#[test]
fn keeps_a_newer_trails_changes_and_shows_only_what_it_can_read_of_them() {
    let repo = GixFixture::new();
    let mut session = session(&repo);
    let created = session
        .task_create(&"APP".parse().unwrap(), None, draft("First"))
        .unwrap();
    let id = created.id;
    let author = created.reporter.clone().unwrap();
    // A member that format 1 doesn't define makes the payload unreadable, and
    // a revision it doesn't know makes the whole envelope unreadable.
    let payload = Record::parse(
        format!(
            r#"{{"author":"{}","entity":"{id}","lamport":2,"nonce":"{}","op":"set_field","payload":{{"extra":true,"field":"priority","value":"LOW"}},"source":"command","ts":5,"type":"task","v":1}}"#,
            author.id,
            Nonce::generate()
        )
        .as_bytes(),
    )
    .unwrap();
    let envelope_too = Record::parse(
        format!(r#"{{"entity":"{id}","lamport":3,"op":"teleport","type":"task","v":2}}"#)
            .as_bytes(),
    )
    .unwrap();
    append_records(|| repo.open(), &[payload, envelope_too]);

    let changes = session.task_history(&created.key.parse().unwrap()).unwrap();

    let [_, newer_payload, newer_envelope] = &changes[..] else {
        panic!("expected three changes: {changes:?}");
    };
    assert_eq!(newer_payload.op, "set_field");
    assert_eq!(
        newer_payload.content,
        Content::NewerPayload {
            envelope: Envelope {
                source: Source::Command,
                author: Some(author),
                time: 5,
            },
        }
    );
    assert_eq!(newer_envelope.op, "teleport");
    assert_eq!(newer_envelope.content, Content::NewerEnvelope);
}
