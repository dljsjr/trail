use std::rc::Rc;
use trail_backend_gix::CommitMeta;
use trail_commands::Session;
use trail_history::{Change, ConflictTarget, Detail, Envelope, Set};
use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_keys::ProjectKey;
use trail_op::{
    CanonicalObject, EntityType, OpKind, Operation, OperationData, Origin, Record, Source, Subject,
};
use trail_payload::ConflictPart;
use trail_schema::{Schema, UNASSIGNED, UNASSIGNED_NAME};
use trail_store::{NewOperation, NewOrigin, Store};
use trail_task::{Changes, Draft};
use trail_testkit::{GixFixture, append_records};
use trail_views::{FieldValue, Label, TaskSummary};

use crate::{CloneConfig, project};

const META: CommitMeta<'static> = CommitMeta {
    name: "Test User",
    email: "test@example.com",
    seconds: 100,
    message: "Append test changes",
};

fn session(repo: &GixFixture) -> Session<CloneConfig> {
    let mut session = Session::init(
        repo.open(),
        CloneConfig::default(),
        Rc::new(()),
        crate::schema(),
        Box::new(()),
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
    &change.envelope
}

fn detail(change: &Change) -> &Detail {
    &change.detail
}

fn sets(change: &Change) -> &[Set] {
    let (Detail::Created(sets) | Detail::Sets(sets)) = detail(change) else {
        panic!("expected a change that sets parts: {change:?}");
    };
    sets
}

/// A record as a merge appends it: no nonce and no author.
fn merge_record(
    entity: EntityId,
    kind: OpKind,
    lamport: u64,
    resolves: Vec<OpId>,
    payload: &str,
) -> Record {
    Operation::new(
        EntityType::Task,
        kind,
        Subject::Change(entity),
        Origin::Merge,
        OperationData {
            lamport: (lamport).try_into().unwrap(),
            resolves: resolves.into_iter().collect(),
            ts: 1_796_000_000_000_u64.try_into().unwrap(),
            payload: CanonicalObject::from_bytes(payload.as_bytes()).unwrap(),
        },
    )
    .unwrap()
    .encode()
    .unwrap()
}

#[test]
fn lists_a_tasks_changes_in_log_order_with_source_author_and_time() {
    let repo = GixFixture::new();
    let mut session = session(&repo);
    let created = session
        .task_create(
            &"APP".parse().unwrap(),
            None,
            draft("First"),
            Default::default(),
        )
        .unwrap();
    let task = created.key.parse().unwrap();
    let updated = session
        .task_update(
            &task,
            Changes {
                priority: Some(Schema::format_1().parse_task_priority("HIGH").unwrap()),
                ..Changes::default()
            },
            Default::default(),
        )
        .unwrap();

    let changes = session.task_history(&task).unwrap();

    let [create, update] = &changes[..] else {
        panic!("expected two changes: {changes:?}");
    };
    let author = created.reporter.clone();
    assert_eq!(author.name.as_deref(), Some("Trail User"));
    for (change, op, time) in [
        (create, "create", created.created_at),
        (update, "set_field", updated.updated_at),
    ] {
        assert_eq!(change.op, op);
        assert_eq!(envelope(change).source, Source::Command);
        assert_eq!(envelope(change).author.as_ref(), Some(&author));
        assert_eq!(envelope(change).time, time);
    }
    assert_eq!(create.id, created.id.to_string().parse().unwrap());
    assert!(matches!(detail(create), Detail::Created(_)));
    assert_eq!(
        sets(create),
        [
            Set::Placement {
                project: Label {
                    id: created.project.id,
                    name: Some("APP".into()),
                },
                kind: "TASK".into(),
                parent: None,
            },
            Set::Field {
                name: "assignee".parse().unwrap(),
                value: FieldValue::Identity(Label {
                    id: UNASSIGNED,
                    name: Some(UNASSIGNED_NAME.into())
                }),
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
        .task_create(
            &"APP".parse().unwrap(),
            None,
            draft("First"),
            Default::default(),
        )
        .unwrap();
    let id = created.id;
    let task = created.key.parse().unwrap();
    let base = session.task_history(&task).unwrap()[0].id;
    append(
        &repo,
        &created,
        1,
        Source::Command,
        &[
            (OpKind::SetField, r#"{"field":"priority","value":"HIGH"}"#),
            (OpKind::SetField, r#"{"field":"priority","value":"LOW"}"#),
        ],
    );
    let history = session.task_history(&task).unwrap();
    let mut parents = [history[1].id, history[2].id];
    parents.sort();
    let [left, right] = parents;
    let target = format!(r#"{{"entity":"{id}","part":"field:priority"}}"#);
    let conflict = merge_record(
        id,
        OpKind::Conflict,
        4,
        vec![],
        &format!(
            r#"{{"kind":"concurrent","metadata":{{"base":"{base}"}},"parents":["{left}","{right}"],"targets":[{target}]}}"#
        ),
    );
    let resolve = merge_record(
        id,
        OpKind::SetField,
        5,
        vec![conflict.id()],
        r#"{"field":"priority","value":"LOW"}"#,
    );
    append_records(|| repo.open(), std::slice::from_ref(&conflict));
    let store = Store::open(repo.open()).unwrap();
    let view = trail_views::State::read(&store, session.schema())
        .unwrap()
        .view(session.schema())
        .unwrap();
    let expected = view
        .tasks
        .into_iter()
        .find(|view| view.summary.id == id)
        .unwrap();
    assert_eq!(expected.conflicts.len(), 1);
    assert_eq!(session.task_show(&task).unwrap(), expected);
    assert_eq!(session.task_show(&task).unwrap(), expected);

    append_records(|| repo.open(), &[resolve]);
    let changes = session.task_history(&task).unwrap();

    let [_, _, _, found, resolved] = &changes[..] else {
        panic!("expected five changes: {changes:?}");
    };
    for (change, op) in [(found, "conflict"), (resolved, "set_field")] {
        assert_eq!(change.op, op);
        assert_eq!(envelope(change).source, Source::Merge);
        assert_eq!(envelope(change).author, None);
    }
    assert_eq!(
        detail(found),
        &Detail::Conflict(ConflictTarget {
            task: Label {
                id,
                name: Some(created.key.clone())
            },
            part: ConflictPart::Field("priority".parse().unwrap()),
        })
    );
    assert_eq!(found.resolves, []);
    assert_eq!(sets(resolved), [field("priority", "LOW")]);
    assert_eq!(resolved.resolves, [conflict.id()]);
}

#[test]
fn a_cached_record_preserves_body_conflicts_and_unset_field_sides() {
    let repo = GixFixture::new();
    let mut session = session(&repo);
    let created = session
        .task_create(
            &"APP".parse().unwrap(),
            None,
            draft("A conflicted task"),
            Default::default(),
        )
        .unwrap();
    let id = created.id;
    let task = created.key.parse().unwrap();
    append(
        &repo,
        &created,
        1,
        Source::Command,
        &[
            (OpKind::SetBody, r#"{"body":"One\nline"}"#),
            (OpKind::SetBody, r#"{"body":"Two \"quotes\""}"#),
            (
                OpKind::SetField,
                r#"{"field":"legacy_keys","value":["OLD-1"]}"#,
            ),
            (OpKind::UnsetField, r#"{"field":"legacy_keys"}"#),
            (
                OpKind::SetField,
                r#"{"field":"legacy_keys","value":["OLD-2"]}"#,
            ),
        ],
    );
    let history = session.task_history(&task).unwrap();
    let [
        create,
        body_left,
        body_right,
        alias_base,
        alias_left,
        alias_right,
    ] = &history[..]
    else {
        panic!("expected the create and both changes to each part: {history:?}");
    };
    let observations = [
        (7, "body", create.id, [body_left.id, body_right.id]),
        (8, "field:legacy_keys", alias_base.id, [alias_left.id, alias_right.id]),
    ].map(|(time, part, base, mut parents)| {
        parents.sort();
        let [left, right] = parents;
        merge_record(id, OpKind::Conflict, time, vec![], &format!(
            r#"{{"kind":"concurrent","metadata":{{"base":"{base}"}},"parents":["{left}","{right}"],"targets":[{{"entity":"{id}","part":"{part}"}}]}}"#,
        ))
    });
    append_records(|| repo.open(), &observations);
    let store = Store::open(repo.open()).unwrap();
    let view = trail_views::State::read(&store, session.schema())
        .unwrap()
        .view(session.schema())
        .unwrap();
    let expected = view
        .tasks
        .into_iter()
        .find(|view| view.summary.id == id)
        .unwrap();
    assert!(matches!(&expected.conflicts[..], [
        trail_views::ConflictView::Field { values, .. }, trail_views::ConflictView::Body(_),
    ] if values.sides.iter().any(Option::is_none)));
    assert_eq!(session.task_show(&task).unwrap(), expected);

    assert_eq!(session.task_show(&task).unwrap(), expected);
}

/// Appends changes through the store's writer, as a hand edit import does.
fn append(
    repo: &GixFixture,
    task: &TaskSummary,
    ts: u64,
    source: Source,
    changes: &[(OpKind, &str)],
) {
    let store = Store::open(repo.open()).unwrap();
    let mut lock = store.lock(|_| {}).unwrap();
    let mut txn = lock.txn().unwrap();
    let author = task.reporter.id;
    let origin = match source {
        Source::Command => NewOrigin::Command(author),
        Source::ManualEdit => NewOrigin::ManualEdit(author),
        Source::Merge | Source::Import => panic!("this fixture appends ordinary user changes"),
    };
    let ops = changes
        .iter()
        .map(|(kind, payload)| NewOperation {
            kind: kind.clone(),
            payload: CanonicalObject::from_bytes(payload.as_bytes()).unwrap(),
            origin: origin.clone(),
            ts: ts.try_into().unwrap(),
            resolves: Default::default(),
        })
        .collect();
    txn.append(EntityType::Task, Some(task.id), ops).unwrap();
    txn.commit(&META).unwrap().confirm(&mut ()).unwrap();
}

#[test]
fn names_the_parts_that_body_and_relation_changes_set() {
    let repo = GixFixture::new();
    let mut session = session(&repo);
    let app: ProjectKey = "APP".parse().unwrap();
    let peer = session
        .task_create(&app, None, draft("Peer"), Default::default())
        .unwrap();
    let created = session
        .task_create(&app, None, draft("First"), Default::default())
        .unwrap();
    let relation = format!(r#"{{"peer":"{}","relation":"depends_on"}}"#, peer.id);
    append(
        &repo,
        &created,
        100,
        Source::ManualEdit,
        &[
            (OpKind::SetBody, r#"{"body":""}"#),
            (OpKind::UnsetField, r#"{"field":"resolution"}"#),
            (OpKind::AddRelation, &relation),
            (OpKind::RemoveRelation, &relation),
        ],
    );

    let changes = session.task_history(&created.key.parse().unwrap()).unwrap();

    let peer = Label {
        id: peer.id,
        name: Some(peer.key),
    };
    let relation = |present| Set::Relation {
        relation: "depends_on".parse().unwrap(),
        peer: peer.clone(),
        present,
    };
    let expected = [
        Set::Body(String::new()),
        Set::UnsetField("resolution".parse().unwrap()),
        relation(true),
        relation(false),
    ];
    let set: Vec<_> = changes[1..].iter().flat_map(sets).cloned().collect();
    assert_eq!(set, expected);
}

#[test]
fn keeps_each_source_as_stored_and_the_log_order_whatever_the_clock_said() {
    let repo = GixFixture::new();
    let mut session = session(&repo);
    let created = session
        .task_create(
            &"APP".parse().unwrap(),
            None,
            draft("First"),
            Default::default(),
        )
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
        Source::Command,
        &[(OpKind::SetField, title)],
    );

    let changes = session.task_history(&created.key.parse().unwrap()).unwrap();

    let stored: Vec<_> = changes[1..]
        .iter()
        .map(|change| {
            (
                envelope(change).source.as_str(),
                envelope(change).time.millis(),
            )
        })
        .collect();
    assert_eq!(stored, [("manual_edit", 2), ("command", 1)]);
}
