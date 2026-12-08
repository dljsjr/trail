use serde_json::{Value, json};

use crate::Trail;

fn board() -> Trail {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    trail
}

fn create(trail: &Trail, title: &str) -> Value {
    trail.json(&["task", "create", "-p", "APP", "-t", title])
}

fn key(task: &Value) -> &str {
    task["key"].as_str().unwrap()
}

fn id(task: &Value) -> &str {
    task["id"].as_str().unwrap()
}

fn show(trail: &Trail, task: &Value) -> Value {
    trail.json(&["task", "show", id(task)])
}

fn tip(trail: &Trail) -> String {
    trail.git(&["rev-parse", "refs/trail/data"])
}

fn assert_no_local_identity(trail: &Trail) {
    let checked = trail_repository::open(&trail.dir).unwrap();
    assert_eq!(trail_git_config::identity(&checked).unwrap(), None);
}

#[test]
fn create_commits_all_outgoing_relations_with_the_new_task() {
    let trail = board();
    let build = create(&trail, "Build");
    let deploy = create(&trail, "Deploy");
    let blockers = format!("{}, {}", id(&build), key(&deploy));
    let before = tip(&trail);

    let task = trail.json(&[
        "task",
        "create",
        "-p",
        "APP",
        "-t",
        "Ship it",
        "--blocked-by",
        &blockers,
        "--depends-on",
        id(&build),
        "--related",
        key(&deploy),
    ]);

    let [build, deploy] = [&build, &deploy].map(|peer| show(&trail, peer));
    let (build_key, deploy_key) = (key(&build), key(&deploy));
    let mut sorted = [build_key, deploy_key];
    sorted.sort_unstable();
    assert_eq!(task["blocked_by"], json!(sorted));
    assert_eq!(task["depends_on"], json!([build_key]));
    assert_eq!(task["related"], json!([deploy_key]));
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data^"]), before);
    let history = trail.json(&["task", "history", key(&task)]);
    let [created, added @ ..] = history.as_array().unwrap().as_slice() else {
        panic!("expected a create and relation adds: {history}");
    };
    assert_eq!(created["op"], "create");
    assert_eq!(added.len(), 4, "{history}");
    assert!(added.iter().all(|entry| {
        entry["op"] == "add_relation"
            && entry["source"] == "command"
            && entry["author"] == created["author"]
    }));
    let mut sets: Vec<_> = added.iter().map(|entry| entry["set"].clone()).collect();
    sets.sort_by_key(Value::to_string);
    assert_eq!(
        sets,
        [
            json!({"blocked_by": {"added": sorted[0]}}),
            json!({"blocked_by": {"added": sorted[1]}}),
            json!({"depends_on": {"added": build_key}}),
            json!({"related": {"added": deploy_key}}),
        ]
    );
    assert_eq!(build["blocked_by"], json!([]));
}

#[test]
fn create_refuses_two_spellings_of_the_same_peer_without_a_write() {
    let trail = board();
    let peer = create(&trail, "Peer");
    let peer_key = key(&peer);
    let peers = format!("{}, {peer_key}", peer["id"].as_str().unwrap());
    trail.git(&["config", "--unset", "trail.identity"]);
    let before = tip(&trail);

    let refused = trail.run(&[
        "task",
        "create",
        "-p",
        "APP",
        "-t",
        "Refused",
        "--related",
        &peers,
    ]);

    assert_eq!(refused.code, 1, "{}", refused.stdout);
    assert_eq!(refused.stdout, "");
    assert_eq!(
        refused.stderr,
        format!("Error: The `related` list repeats task `{peer_key}`\n")
    );
    assert_eq!(tip(&trail), before);
    assert_no_local_identity(&trail);
}

#[test]
fn update_replaces_only_the_named_sets_and_records_only_changed_peers() {
    let trail = board();
    let keep = create(&trail, "Keep");
    let remove = create(&trail, "Remove");
    let add = create(&trail, "Add");
    let original = trail.json(&[
        "task",
        "create",
        "-p",
        "APP",
        "-t",
        "Original",
        "--blocked-by",
        &format!("{},{}", id(&remove), id(&keep)),
        "--related",
        id(&remove),
    ]);
    let target = key(&original);
    let [keep, remove, add] = [&keep, &remove, &add].map(|peer| show(&trail, peer));
    let (keep, remove, add) = (key(&keep), key(&remove), key(&add));
    let history_before = trail.json(&["task", "history", target]);
    let before = tip(&trail);

    let updated = trail.json(&[
        "task",
        "update",
        target,
        "--title",
        "Updated",
        "--blocked-by",
        &format!("{keep},{add}"),
        "--depends-on",
        remove,
    ]);

    let mut blockers = [keep, add];
    blockers.sort_unstable();
    assert_eq!(updated["blocked_by"], json!(blockers));
    assert_eq!(updated["depends_on"], json!([remove]));
    assert_eq!(updated["related"], json!([remove]));
    assert_eq!(updated["title"], "Updated");
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data^"]), before);
    let history = trail.json(&["task", "history", target]);
    let (old, edits) = history
        .as_array()
        .unwrap()
        .split_at(history_before.as_array().unwrap().len());
    assert_eq!(json!(old), history_before);
    let mut changes: Vec<_> = edits
        .iter()
        .map(|entry| (entry["op"].as_str().unwrap(), entry["set"].clone()))
        .collect();
    changes.sort_by_key(|(_, set)| set.to_string());
    assert_eq!(
        changes,
        [
            ("add_relation", json!({"blocked_by": {"added": add}})),
            (
                "remove_relation",
                json!({"blocked_by": {"removed": remove}})
            ),
            ("add_relation", json!({"depends_on": {"added": remove}})),
            ("set_field", json!({"title": "Updated"})),
        ]
    );
}

#[test]
fn supplying_equal_relation_sets_succeeds_without_writing_or_an_author() {
    let trail = board();
    let first = create(&trail, "First");
    let second = create(&trail, "Second");
    let (first, second) = (id(&first), id(&second));
    let task = trail.json(&[
        "task",
        "create",
        "-p",
        "APP",
        "-t",
        "Original",
        "--blocked-by",
        &format!("{first},{second}"),
    ]);
    trail.git(&["config", "--unset", "trail.identity"]);
    trail.git(&["config", "--global", "--unset", "user.name"]);
    trail.git(&["config", "--global", "--unset", "user.email"]);
    let before = tip(&trail);

    let unchanged = trail.json(&[
        "task",
        "update",
        id(&task),
        "--blocked-by",
        &format!("{second},{first}"),
        "--related",
        "",
    ]);

    assert_eq!(unchanged, task);
    assert_eq!(tip(&trail), before);
    assert_no_local_identity(&trail);
}

#[test]
fn an_empty_argument_clears_only_its_relation_set() {
    let trail = board();
    let peer = create(&trail, "Peer");
    let task = trail.json(&[
        "task",
        "create",
        "-p",
        "APP",
        "-t",
        "Task",
        "--blocked-by",
        id(&peer),
        "--related",
        id(&peer),
    ]);
    let peer = show(&trail, &peer);

    let cleared = trail.json(&["task", "update", id(&task), "--blocked-by", ""]);

    assert_eq!(cleared["blocked_by"], json!([]));
    assert_eq!(cleared["related"], json!([key(&peer)]));
    let history = trail.json(&["task", "history", id(&task)]);
    let [_, _, _, last] = history.as_array().unwrap().as_slice() else {
        panic!("expected one removal after creation and two additions: {history}");
    };
    assert_eq!(last["op"], "remove_relation");
    assert_eq!(last["set"], json!({"blocked_by": {"removed": key(&peer)}}));
}

#[test]
fn an_unknown_relation_peer_refuses_the_whole_update() {
    let trail = board();
    let peer = create(&trail, "Peer");
    let task = create(&trail, "Original");
    let original = show(&trail, &task);
    let peers = format!("{},MISSING-1", id(&peer));
    trail.git(&["config", "--unset", "trail.identity"]);
    let before = tip(&trail);

    let refused = trail.run(&[
        "-f",
        "json",
        "task",
        "update",
        id(&task),
        "--title",
        "Not saved",
        "--related",
        &peers,
    ]);

    assert_eq!(refused.code, 1, "{}", refused.stdout);
    assert_eq!(refused.stdout, "");
    assert!(
        refused
            .stderr
            .starts_with("Error: No task matches `MISSING-1`\n"),
        "{}",
        refused.stderr
    );
    assert_eq!(tip(&trail), before);
    assert_eq!(show(&trail, &task), original);
    assert_no_local_identity(&trail);
}

#[test]
fn an_ambiguous_relation_ref_lists_the_candidates_without_writing() {
    let trail = board();
    let first = create(&trail, "First");
    let second = create(&trail, "Second");
    let task = create(&trail, "Target");
    let store = trail_store::Store::open(trail.backend()).unwrap();
    let lock = store.lock(|_| {}).unwrap();
    let mut txn = lock.txn().unwrap();
    for peer in [&first, &second] {
        let alias = trail_jcs::Value::Array(vec![trail_jcs::Value::String("OLD-17".into())]);
        txn.append(
            trail_op::EntityType::Task,
            Some(id(peer).parse().unwrap()),
            vec![trail_store::NewOperation {
                kind: trail_op::OpKind::SetField,
                ts: trail_op::Timestamp::EPOCH,
                payload: trail_payload::encode_set_field(trail_schema::fields::LEGACY_KEYS, alias)
                    .unwrap(),
                origin: trail_store::NewOrigin::Command(
                    peer["reporter"]["id"].as_str().unwrap().parse().unwrap(),
                ),
                resolves: Default::default(),
            }],
        )
        .unwrap();
    }
    txn.commit(
        &trail_backend_gix::CommitMeta {
            name: "Test User",
            email: "test@example.com",
            seconds: 0,
            message: "Plant two matching legacy keys",
        },
        &mut (),
    )
    .unwrap();
    drop(lock);
    let before = tip(&trail);

    let refused = trail.run(&["task", "update", id(&task), "--depends-on", "OLD-17"]);

    assert_eq!(refused.code, 1, "{}", refused.stdout);
    assert_eq!(refused.stdout, "");
    assert!(
        refused
            .stderr
            .starts_with("Error: More than one task matches `OLD-17`\n"),
        "{}",
        refused.stderr
    );
    for peer in [&first, &second] {
        assert!(refused.stderr.contains(id(peer)), "{}", refused.stderr);
    }
    assert_eq!(tip(&trail), before);
}

#[test]
fn an_empty_element_in_a_nonempty_relation_list_is_a_usage_error() {
    let trail = board();
    let peer = create(&trail, "Peer");
    let before = tip(&trail);

    let refused = trail.run(&[
        "task",
        "create",
        "-p",
        "APP",
        "-t",
        "Not saved",
        "--related",
        &format!("{},", key(&peer)),
    ]);

    assert_eq!(refused.code, 2, "{}", refused.stdout);
    assert_eq!(refused.stdout, "");
    assert!(
        refused.stderr.contains("--related <KEYS>"),
        "{}",
        refused.stderr
    );
    assert!(
        refused.stderr.contains("must be a task key or a task ID"),
        "{}",
        refused.stderr
    );
    assert_eq!(tip(&trail), before);
}

#[test]
fn updating_to_a_new_blocker_or_dependency_cycle_refuses_the_entire_write() {
    for flag in ["--blocked-by", "--depends-on"] {
        let trail = board();
        let root = create(&trail, "Root");
        let middle = trail.json(&[
            "task",
            "create",
            "-p",
            "APP",
            "-t",
            "Middle",
            flag,
            id(&root),
        ]);
        let last = trail.json(&[
            "task",
            "create",
            "-p",
            "APP",
            "-t",
            "Last",
            flag,
            id(&middle),
        ]);
        let original = show(&trail, &root);
        trail.git(&["config", "--unset", "trail.identity"]);
        let before = tip(&trail);

        for peer in [id(&root), id(&last)] {
            let refused = trail.run(&[
                "task",
                "update",
                id(&root),
                flag,
                peer,
                "--title",
                "Not saved",
            ]);

            assert_eq!(refused.code, 1, "{flag} {peer}: {}", refused.stdout);
            assert_eq!(refused.stdout, "");
            assert!(
                refused.stderr.to_ascii_lowercase().contains("cycle"),
                "{}",
                refused.stderr
            );
            assert!(
                refused.stderr.contains(key(&original)),
                "{}",
                refused.stderr
            );
            assert_eq!(tip(&trail), before);
            assert_eq!(show(&trail, &root), original);
            assert_no_local_identity(&trail);
        }
    }
}

#[test]
fn links_may_loop_through_different_graphs_or_through_related_tasks() {
    let trail = board();
    let root = create(&trail, "Root");
    let peer = trail.json(&[
        "task",
        "create",
        "-p",
        "APP",
        "-t",
        "Peer",
        "--blocked-by",
        id(&root),
        "--related",
        id(&root),
    ]);

    let updated = trail.json(&[
        "task",
        "update",
        id(&root),
        "--depends-on",
        id(&peer),
        "--related",
        &format!("{},{}", id(&root), id(&peer)),
    ]);

    let peer = show(&trail, &peer);
    let mut related = [key(&updated), key(&peer)];
    related.sort_unstable();
    assert_eq!(updated["blocked_by"], json!([]));
    assert_eq!(updated["depends_on"], json!([key(&peer)]));
    assert_eq!(updated["related"], json!(related));
    assert_eq!(peer["blocked_by"], json!([key(&updated)]));
    assert_eq!(peer["related"], json!([key(&updated)]));
}
