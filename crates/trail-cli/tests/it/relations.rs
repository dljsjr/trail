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
