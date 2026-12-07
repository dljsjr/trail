use std::os::unix::fs::MetadataExt;

use trail_backend_gix::{Commit, Swap};
use trail_keys::{DisplayKeys, TaskRef};
use trail_payload::encode_set_field;
use trail_projection::project as projection_of;
use trail_views::{Error, TaskView, show};

use super::*;

fn selected(state: &State, schema: &Schema, id: EntityId) -> TaskView {
    state
        .view(schema)
        .unwrap()
        .tasks
        .into_iter()
        .find(|task| task.id == id)
        .unwrap()
}

fn set(store: &Store, id: EntityId, name: &str, value: trail_jcs::Value) {
    let payload = encode_set_field(name.parse().unwrap(), value).unwrap();
    append(
        store,
        EntityType::Task,
        Some(id),
        (OpKind::SetField, payload),
    );
}

fn link(store: &Store, id: EntityId, relation: &trail_payload::RelationType, peer: EntityId) {
    let payload = encode_relation(Relation {
        relation: relation.clone(),
        peer,
    })
    .unwrap();
    append(
        store,
        EntityType::Task,
        Some(id),
        (OpKind::AddRelation, payload),
    );
}

#[test]
fn an_old_index_cannot_hide_a_new_cycle() {
    let (repo, store) = initialized_store();
    let schema = Schema::format_1();
    let project = project(&store, "APP");
    let [id, peer] = [(); 2].map(|()| task(&store, &schema, project));
    let reference = id.to_string().parse().unwrap();
    let initial = show(&store, &schema, &reference, |_| {}).unwrap();
    assert!(initial.view.rule_conflicts.is_empty());
    let path = repo.path().join("trail/cache/index");
    let original = std::fs::read(&path).unwrap();
    for (source, target) in [(id, peer), (peer, id)] {
        link(&store, source, schema.dependency_relation(), target);
    }
    let state = State::read(&store, &schema).unwrap();
    let expected = selected(&state, &schema, id);
    assert!(
        matches!(&expected.rule_conflicts[..], [RuleConflict::Cycle { relation, .. }] if relation == schema.dependency_relation())
    );
    std::fs::write(&path, original).unwrap();

    assert_eq!(
        show(&store, &schema, &reference, |_| {}).unwrap().view,
        expected
    );
    assert_eq!(
        show(&store, &schema, &reference, |_| {}).unwrap().view,
        expected
    );
}

#[test]
fn warm_show_includes_the_same_open_subtask_and_blocker_as_the_store() {
    let (_repo, store) = initialized_store();
    let schema = Schema::format_1();
    let project = project(&store, "APP");
    let [id, blocker] = [(); 2].map(|()| task(&store, &schema, project));
    let draft = trail_task::Draft {
        title: "Subtask".parse().unwrap(),
        kind: None,
        priority: None,
        body: None,
    };
    let kind = schema.parse_task_kind("task").unwrap();
    let parent = trail_task::Parent {
        id,
        project,
        kind: &kind,
    };
    let create = draft
        .create(&schema, project, Some(parent), author(&store))
        .unwrap();
    let child = append(
        &store,
        EntityType::Task,
        None,
        (OpKind::Create, encode_create(create).unwrap()),
    );
    set(
        &store,
        id,
        "status",
        trail_jcs::Value::String("COMPLETE".into()),
    );
    set(
        &store,
        id,
        "resolution",
        trail_jcs::Value::String("DONE".into()),
    );
    link(&store, id, schema.blocker_relation(), blocker);
    let state = State::read(&store, &schema).unwrap();
    let expected = selected(&state, &schema, id);
    assert!(matches!(&expected.rule_conflicts[..], [
        RuleConflict::OpenSubtask { subtask, .. }, RuleConflict::OpenBlocker { blocker: open, .. }
    ] if subtask.id == child && open.id == blocker));
    let reference = id.to_string().parse().unwrap();
    show(&store, &schema, &reference, |_| {}).unwrap();

    assert_eq!(
        show(&store, &schema, &reference, |_| {}).unwrap().view,
        expected
    );
}

#[test]
fn a_new_commit_with_the_same_tree_uses_the_index_and_returns_the_new_tip() {
    let (repo, store) = initialized_store();
    let schema = Schema::format_1();
    let project = project(&store, "APP");
    let id = task(&store, &schema, project);
    let reference = id.to_string().parse().unwrap();
    let initial = show(&store, &schema, &reference, |_| {}).unwrap();
    let path = repo.path().join("trail/cache/index");
    let inode = path.metadata().unwrap().ino();
    let backend = repo.open();
    let guard = backend.lock(|_| {}).unwrap();
    let tree = backend.commit(initial.tip).unwrap().tree;
    let next = backend
        .write_commit(
            &guard,
            Commit {
                tree,
                parents: vec![initial.tip],
            },
            &META,
        )
        .unwrap();
    assert_eq!(
        backend
            .compare_and_swap(&guard, Some(initial.tip), next)
            .unwrap(),
        Swap::Moved
    );

    let after = show(&store, &schema, &reference, |_| {}).unwrap();

    assert_ne!(next, initial.tip);
    assert_eq!(after.tip, next);
    assert_eq!(after.view, initial.view);
    assert_eq!(path.metadata().unwrap().ino(), inode);
}

#[test]
fn warm_lookup_resolves_the_same_legacy_keys_prefixes_and_failures_as_the_store() {
    let (_repo, store) = initialized_store();
    let schema = Schema::format_1();
    let project = project(&store, "APP");
    let [id, peer] = [(); 2].map(|()| task(&store, &schema, project));
    for (task, keys) in [(id, vec!["OLD-1", "OLD-2"]), (peer, vec!["OLD-2"])] {
        set(
            &store,
            task,
            "legacy_keys",
            trail_jcs::Value::Array(
                keys.into_iter()
                    .map(|key| trail_jcs::Value::String(key.into()))
                    .collect(),
            ),
        );
    }
    let state = State::read(&store, &schema).unwrap();
    let expected = selected(&state, &schema, id);
    show(&store, &schema, &expected.key.parse().unwrap(), |_| {}).unwrap();
    let id = id.to_string();
    let prefix = id.get(..id.len() - 1).unwrap();
    for spelling in ["OLD-1", prefix] {
        assert_eq!(
            show(&store, &schema, &spelling.parse().unwrap(), |_| {})
                .unwrap()
                .view,
            expected
        );
    }
    let entries = state.key_entries().unwrap();
    for spelling in ["OLD-2", "OTHER-1234"] {
        let reference: TaskRef = spelling.parse().unwrap();
        let expected = DisplayKeys::new(&entries)
            .resolve_task(&reference)
            .unwrap_err();
        let actual = show(&store, &schema, &reference, |_| {}).err().unwrap();
        assert!(
            matches!(actual, Error::Resolve(ref error) if *error == expected),
            "{actual}"
        );
    }
}

#[test]
fn a_record_at_the_right_path_with_the_wrong_entity_is_a_miss() {
    let (repo, store) = initialized_store();
    let schema = Schema::format_1();
    let project = project(&store, "APP");
    let [id, peer] = [(); 2].map(|()| task(&store, &schema, project));
    let reference = id.to_string().parse().unwrap();
    let expected = show(&store, &schema, &reference, |_| {}).unwrap().view;
    let state = State::read(&store, &schema).unwrap();
    let wrong = projection_of(&state.task(peer).unwrap().log);
    let log = store
        .snapshot()
        .unwrap()
        .log_id(EntityType::Task, id)
        .unwrap();
    let dir = repo.path().join("trail/cache");
    trail_state_record::write(&dir, log, wrong).unwrap();
    let records = dir.join("records");
    std::fs::rename(records.join(peer.to_string()), records.join(id.to_string())).unwrap();

    assert_eq!(
        show(&store, &schema, &reference, |_| {}).unwrap().view,
        expected
    );
}

#[test]
fn a_record_with_a_refused_projection_is_rebuilt_from_its_log() {
    let (repo, store) = initialized_store();
    let schema = Schema::format_1();
    let project = project(&store, "APP");
    let id = task(&store, &schema, project);
    let reference = id.to_string().parse().unwrap();
    let expected = show(&store, &schema, &reference, |_| {}).unwrap().view;
    let state = State::read(&store, &schema).unwrap();
    let original = projection_of(&state.task(id).unwrap().log);
    let mut invalid = original.clone();
    invalid.fields.remove(&trail_schema::fields::TITLE);
    let log = store
        .snapshot()
        .unwrap()
        .log_id(EntityType::Task, id)
        .unwrap();
    let dir = repo.path().join("trail/cache");
    trail_state_record::write(&dir, log, invalid).unwrap();

    assert_eq!(
        show(&store, &schema, &reference, |_| {}).unwrap().view,
        expected
    );
    assert_eq!(
        trail_state_record::read(&dir, id, EntityType::Task, log),
        Some(original)
    );
}
