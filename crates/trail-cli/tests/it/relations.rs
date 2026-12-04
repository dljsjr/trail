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

fn tip(trail: &Trail) -> String {
    trail.git(&["rev-parse", "refs/trail/data"])
}

#[test]
fn create_commits_all_outgoing_relations_with_the_new_task() {
    let trail = board();
    let build = create(&trail, "Build");
    let deploy = create(&trail, "Deploy");
    let (build_key, deploy_key) = (key(&build), key(&deploy));
    let blockers = format!("{build_key}, {deploy_key}");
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
        build["id"].as_str().unwrap(),
        "--related",
        deploy_key,
    ]);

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
    assert_eq!(
        trail.json(&["task", "show", build_key])["blocked_by"],
        json!([])
    );
}
