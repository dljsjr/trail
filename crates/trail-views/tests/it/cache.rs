use std::os::unix::fs::MetadataExt;

use trail_backend_gix::{Commit, Swap};
use trail_keys::{DisplayKeys, TaskRef};
use trail_payload::encode_set_field;
use trail_views::{Error, TaskView, show};

use super::*;

fn selected(state: &State, schema: &Schema, id: EntityId) -> TaskView {
    state
        .view(schema)
        .unwrap()
        .tasks
        .into_iter()
        .find(|task| task.summary.id == id)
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
    assert!(initial.rule_conflicts.is_empty());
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

    assert_eq!(show(&store, &schema, &reference, |_| {}).unwrap(), expected);
    assert_eq!(show(&store, &schema, &reference, |_| {}).unwrap(), expected);
}

#[test]
fn refreshing_a_selected_task_saves_the_record_under_its_current_log() {
    let (_repo, store) = initialized_store();
    let schema = Schema::format_1();
    let project = project(&store, "APP");
    let id = task(&store, &schema, project);
    let reference = id.to_string().parse().unwrap();
    show(&store, &schema, &reference, |_| {}).unwrap();
    let before = store
        .snapshot()
        .unwrap()
        .log_id(EntityType::Task, id)
        .unwrap();
    set(
        &store,
        id,
        "title",
        trail_jcs::Value::String("Updated".into()),
    );
    let head = store.head().unwrap();
    let current = head
        .log_location(EntityType::Task, id)
        .unwrap()
        .unwrap()
        .object_id();
    assert_ne!(before, current);

    let view = show(&store, &schema, &reference, |_| {}).unwrap();

    assert_eq!(view.summary.title.as_str(), "Updated");
    let dir = head.cache_dir();
    assert!(trail_state_record::read(&dir, id, current, &schema).is_some());
    assert!(trail_state_record::read(&dir, id, before, &schema).is_none());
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

    assert_eq!(show(&store, &schema, &reference, |_| {}).unwrap(), expected);
}

#[test]
fn a_new_commit_with_the_same_tree_reuses_the_index() {
    let (repo, store) = initialized_store();
    let schema = Schema::format_1();
    let project = project(&store, "APP");
    let id = task(&store, &schema, project);
    let reference = id.to_string().parse().unwrap();
    let initial = show(&store, &schema, &reference, |_| {}).unwrap();
    let before = store.tip().unwrap();
    let path = repo.path().join("trail/cache/index");
    let inode = path.metadata().unwrap().ino();
    let backend = repo.open();
    let guard = backend.lock(|_| {}).unwrap();
    let tree = backend.commit(before).unwrap().tree;
    let next = backend
        .write_commit(
            &guard,
            Commit {
                tree,
                parents: vec![before],
            },
            &META,
        )
        .unwrap();
    assert_eq!(
        backend
            .compare_and_swap(&guard, Some(before), next)
            .unwrap(),
        Swap::Moved
    );

    let after = show(&store, &schema, &reference, |_| {}).unwrap();

    assert_ne!(next, before);
    assert_eq!(store.tip().unwrap(), next);
    assert_eq!(after, initial);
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
    show(
        &store,
        &schema,
        &expected.summary.key.parse().unwrap(),
        |_| {},
    )
    .unwrap();
    let id = id.to_string();
    let prefix = id.get(..id.len() - 1).unwrap();
    for spelling in ["OLD-1", prefix] {
        assert_eq!(
            show(&store, &schema, &spelling.parse().unwrap(), |_| {}).unwrap(),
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
fn the_list_index_round_trips_its_ids_and_refuses_damaged_ones() {
    use trail_list_index::Index;

    let (repo, store) = initialized_store();
    let schema = Schema::format_1();
    let project = project(&store, "APP");
    let [id, peer] = [(); 2].map(|()| task(&store, &schema, project));
    link(&store, id, schema.dependency_relation(), peer);
    let text = id.to_string();
    let reference = text.parse().unwrap();
    let expected = show(&store, &schema, &reference, |_| {}).unwrap();
    let dir = repo.path().join("trail/cache");
    let path = dir.join("index");
    let written = std::fs::read(&path).unwrap();
    let (tree, index) = Index::read(&dir).unwrap();
    assert_eq!(index.tasks[&id].dependencies, [peer].into());
    index.write(&dir, tree).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), written);

    let magic = b"trail-list-index 1\n";
    let json: serde_json::Value = trail_cache_file::read(&path, magic, tree).unwrap();
    let mut bad_key = json.clone();
    let tasks = bad_key["tasks"].as_object_mut().unwrap();
    let row = tasks.remove(&text).unwrap();
    tasks.insert("not-an-id".into(), row);
    let mut bad_element = json;
    let bad_padding = format!("{}1", &text[..text.len() - 1]);
    bad_element["tasks"][&text]["dependencies"]
        .as_array_mut()
        .unwrap()
        .push(bad_padding.into());
    for (location, payload) in [("map key", bad_key), ("set member", bad_element)] {
        trail_cache_file::write(&dir, "index", magic, tree, &payload).unwrap();
        assert!(Index::read(&dir).is_none(), "accepted invalid {location}");
    }

    assert_eq!(show(&store, &schema, &reference, |_| {}).unwrap(), expected);
    assert_eq!(std::fs::read(&path).unwrap(), written);
}

#[test]
fn a_record_at_the_right_path_with_the_wrong_entity_is_a_miss() {
    let (repo, store) = initialized_store();
    let schema = Schema::format_1();
    let project = project(&store, "APP");
    let [id, peer] = [(); 2].map(|()| task(&store, &schema, project));
    let reference = id.to_string().parse().unwrap();
    let expected = show(&store, &schema, &reference, |_| {}).unwrap();
    let state = State::read(&store, &schema).unwrap();
    let wrong = &state.task(peer).unwrap().entity;
    let log = store
        .snapshot()
        .unwrap()
        .log_id(EntityType::Task, id)
        .unwrap();
    let dir = repo.path().join("trail/cache");
    trail_state_record::write(&dir, log, wrong).unwrap();
    let records = dir.join("records");
    std::fs::rename(records.join(peer.to_string()), records.join(id.to_string())).unwrap();

    assert_eq!(show(&store, &schema, &reference, |_| {}).unwrap(), expected);
}

#[test]
fn a_record_with_a_refused_projection_is_rebuilt_from_its_log() {
    let (repo, store) = initialized_store();
    let schema = Schema::format_1();
    let project = project(&store, "APP");
    let id = task(&store, &schema, project);
    let reference = id.to_string().parse().unwrap();
    let expected = show(&store, &schema, &reference, |_| {}).unwrap();
    let state = State::read(&store, &schema).unwrap();
    let original = &state.task(id).unwrap().entity;
    let log = store
        .snapshot()
        .unwrap()
        .log_id(EntityType::Task, id)
        .unwrap();
    let dir = repo.path().join("trail/cache");
    let records = dir.join("records");
    let name = id.to_string();
    let magic = b"trail-state-record 1\n";
    let mut invalid: serde_json::Value =
        trail_cache_file::read(&records.join(&name), magic, log).unwrap();
    invalid.as_object_mut().unwrap().remove("title");
    trail_cache_file::write(&records, &name, magic, log, &invalid).unwrap();
    assert!(trail_state_record::read(&dir, id, log, &schema).is_none());

    assert_eq!(show(&store, &schema, &reference, |_| {}).unwrap(), expected);
    assert_eq!(
        trail_state_record::read(&dir, id, log, &schema).as_ref(),
        Some(original)
    );
}
