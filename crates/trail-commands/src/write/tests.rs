use std::path::PathBuf;

use trail_backend::CommitMeta;
use trail_backend_mem::Mem;
use trail_config::MinKeyLength;
use trail_jcs::Value;
use trail_payload::Placement;
use trail_store::Store;

use super::*;
use crate::{ReadHeld, hand_edits::FileRefusal};

#[test]
fn staging_an_edit_to_a_held_task_refuses_even_without_a_task_command() {
    let meta = CommitMeta {
        name: "User",
        email: "user@example.com",
        seconds: 0,
        message: "Test",
    };
    let store = Store::init(
        Mem::default(),
        MinKeyLength::default(),
        &meta,
        |_| {},
        &mut (),
    )
    .unwrap();
    let lock = store.lock(|_| {}).unwrap();
    let empty = State::read(&store).unwrap();
    let mut txn = lock.txn(EntityType::Task).unwrap();
    let author = "0".repeat(52).parse::<EntityId>().unwrap();
    let fields = [
        ("title", "Example"),
        ("status", "NOT STARTED"),
        ("priority", "MEDIUM"),
    ]
    .into_iter()
    .map(|(name, value)| (name.parse().unwrap(), Value::String(value.to_owned())))
    .chain([(
        "reporter".parse().unwrap(),
        Value::String(author.to_string()),
    )])
    .collect();
    let create = Create {
        fields,
        body: String::new(),
        placement: Some(Placement {
            kind: "TASK".to_owned(),
            parent: None,
            project: author,
        }),
    };
    let id = Change::Create(create)
        .stage(
            &mut txn,
            EntityType::Task,
            Some(author),
            0,
            Source::Command,
            EditAccess {
                state: &empty,
                held: &HeldFiles::default(),
            },
        )
        .unwrap();
    txn.commit(&meta, &mut ()).unwrap();
    let state = State::read(&store).unwrap();
    let path = PathBuf::from("task.md");
    let held = HeldFiles::from_saved(vec![ReadHeld {
        entity: id,
        path: path.clone(),
        reason: FileRefusal::MissingBase.diagnostic(),
    }]);
    let task = &state.tasks[&id];
    let change = Change::Edit(
        task,
        EntityEdits {
            assignments: vec![Assignment::Body("New body".to_owned())],
            ..Default::default()
        },
    );
    let mut txn = lock.txn(EntityType::Task).unwrap();

    let result = change.stage(
        &mut txn,
        EntityType::Task,
        Some(author),
        1,
        Source::Command,
        EditAccess {
            state: &state,
            held: &held,
        },
    );

    assert!(
        matches!(result, Err(Error::HeldEdit { path: ref actual, .. }) if actual == &path),
        "{result:?}"
    );
    assert!(matches!(
        txn.commit(&meta, &mut ()),
        Err(trail_store::Error::EmptyTransaction)
    ));
}
