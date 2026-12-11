use serde_json::Value;
use trail_op::EntityType;
use trail_store::Store;
use trail_testkit::append_records;

use crate::Trail;

fn task_payloads(trail: &Trail, id: &str) -> Vec<Value> {
    let store = Store::open(trail.backend()).unwrap();
    let log = store
        .snapshot()
        .unwrap()
        .log(EntityType::Task, id.parse().unwrap())
        .unwrap()
        .unwrap();
    log.records()
        .iter()
        .map(|record| {
            serde_json::from_slice::<Value>(record.as_bytes()).unwrap()["payload"].clone()
        })
        .collect()
}

#[test]
fn task_create_stores_citations_in_inline_titles_and_block_bodies() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    trail.ok(&["project", "create", "NOTES", "--name", "Notes"]);
    let target = trail.json(&["task", "create", "-p", "APP", "-t", "Target"]);
    let key = target["key"].as_str().unwrap();
    let suffix = key.strip_prefix("APP-").unwrap();
    let short = format!("APP-{}", suffix.chars().next().unwrap());
    let token = format!("<trail:task:{}>", target["id"].as_str().unwrap());
    let title = format!("    {key}");
    let body = format!("    {key}\n\nSee {short}, {key}.");

    let note = trail.json(&[
        "task", "create", "-p", "NOTES", "-t", &title, "--desc", &body,
    ]);

    let payloads = task_payloads(&trail, note["id"].as_str().unwrap());
    assert_eq!(payloads[0]["fields"]["title"], format!("    {token}"));
    assert_eq!(
        payloads[0]["body"],
        format!("    {key}\n\nSee {short}, {token}.")
    );
}

fn ambiguity(trail: &Trail, template: &str) -> (String, [String; 2]) {
    let store = Store::open(trail.backend()).unwrap();
    let log = store
        .snapshot()
        .unwrap()
        .log(EntityType::Task, template.parse().unwrap())
        .unwrap()
        .unwrap();
    let pair = crate::task_files::colliding(log.records().first());
    let mut ids = pair.each_ref().map(|record| record.entity().to_string());
    ids.sort();
    let mention = format!("APP-{}", &ids[0][..4]);
    append_records(|| trail.backend(), &pair);
    (mention, ids)
}

#[test]
fn an_ambiguous_mention_refuses_the_whole_update_and_names_its_matches() {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let task = trail.json(&["task", "create", "-p", "APP", "-t", "Task"]);
    let id = task["id"].as_str().unwrap();
    let (mention, [first, second]) = ambiguity(&trail, id);
    let before = trail.git(&["rev-parse", "refs/trail/data"]);

    let refused = trail.run(&[
        "task",
        "update",
        id,
        "--desc",
        &format!("See {mention}."),
        "--priority",
        "HIGH",
    ]);

    assert_eq!(refused.code, 1, "{}", refused.stderr);
    assert!(refused.stdout.is_empty());
    assert_eq!(
        refused.stderr,
        format!(
            "Error: More than one task matches `{mention}`\nHint: Use more characters of the ID. These tasks match:\n  {first}\n  {second}\n"
        )
    );
    assert_eq!(trail.git(&["rev-parse", "refs/trail/data"]), before);
}
