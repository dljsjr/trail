use serde_json::{Value, json};

use crate::Trail;

fn session() -> Trail {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    trail
}

fn create(trail: &Trail, title: &str, body: &str) -> Value {
    trail.json(&["task", "create", "-p", "APP", "-t", title, "--desc", body])
}

#[test]
fn text_search_returns_only_matches_in_relevance_order() {
    let trail = session();
    let long = create(
        &trail,
        "Pipeline in the title",
        &"Many unrelated details about the work. ".repeat(60),
    );
    let repeated = create(&trail, "A short report", "pipeline pipeline pipeline");
    let short = create(&trail, "A short report", "pipeline");
    create(&trail, "A different job", "Needs attention");

    let rows = trail.json(&["task", "list", "-q", "PIPELINE"]);

    assert_eq!(rows, json!([repeated, short, long]));
}
