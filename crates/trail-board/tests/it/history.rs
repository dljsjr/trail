use trail_backend_mem::Mem;
use trail_board::{Board, Change, Content, Detail, Envelope, FieldValue, Label, Set};
use trail_jcs::Value;
use trail_op::Source;
use trail_task::{Changes, Draft};
use trail_vocab::Vocabulary;

use crate::{CloneConfig, project};

fn board() -> Board<Mem, CloneConfig, ()> {
    let mut board = Board::init(
        Mem::default(),
        CloneConfig::default(),
        (),
        Default::default(),
        |_| {},
    )
    .unwrap();
    board.project_create(project("APP")).unwrap();
    board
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
    let Content::Understood { envelope, .. } = &change.content;
    envelope
}

fn sets(change: &Change) -> &[Set] {
    let Content::Understood {
        detail: Detail::Sets(sets),
        ..
    } = &change.content;
    sets
}

#[test]
fn lists_a_tasks_changes_in_log_order_with_source_author_and_time() {
    let mut board = board();
    let created = board
        .task_create(&"APP".parse().unwrap(), None, draft("First"))
        .unwrap();
    let task = created.key.parse().unwrap();
    let updated = board
        .task_update(
            &task,
            Changes {
                priority: Some(Vocabulary::format_1().parse_task_priority("HIGH").unwrap()),
                ..Changes::default()
            },
        )
        .unwrap();

    let changes = board.task_history(&task).unwrap();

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
