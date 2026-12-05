use std::fs;

use serde_json::{Value, json};
use trail_testkit::Fixture;

use crate::Trail;

fn session() -> Trail {
    let trail = Trail::initialized();
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    trail
}

fn create(trail: &Trail, title: &str, body: &str) -> Value {
    trail.json(&["task", "create", "-p", "APP", "-t", title, "--desc", body])
}

fn key(task: &Value) -> &str {
    task["key"].as_str().unwrap()
}

fn id(task: &Value) -> &str {
    task["id"].as_str().unwrap()
}

fn current(trail: &Trail, task: &Value) -> Value {
    let mut row = trail.json(&["task", "show", id(task)]);
    let fields = row.as_object_mut().unwrap();
    fields.remove("conflicts");
    fields.remove("rule_conflicts");
    row
}

fn sort_by_key(tasks: &mut [Value]) {
    tasks.sort_by(|a, b| key(a).cmp(key(b)));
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

    let expected = [repeated, short, long].map(|task| current(&trail, &task));
    assert_eq!(rows, json!(expected));
}

#[test]
fn text_search_keeps_task_keys_and_paths_whole() {
    let trail = session();
    let key = create(&trail, "Item", "See APP-4zcg.");
    let path = create(&trail, "Item", "See `src/import.rs`.");
    create(&trail, "Item", "See APP-89xv and src/export.rs.");
    let mut matches = [key, path].map(|task| current(&trail, &task));
    sort_by_key(&mut matches);

    let rows = trail.json(&["task", "list", "--search", "APP-4zcg src/import.rs"]);

    assert_eq!(rows, json!(matches));
}

#[test]
fn text_search_matches_unicode_words_across_case_and_normalization() {
    let trail = session();
    let accented = create(&trail, "Item", "CAFÉ");
    let combining = create(&trail, "Item", "किताब");
    create(&trail, "Item", "Caféine कित");
    let mut matches = [accented, combining].map(|task| current(&trail, &task));
    sort_by_key(&mut matches);

    let rows = trail.json(&["task", "list", "-q", "Cafe\u{301} किताब"]);

    assert_eq!(rows, json!(matches));
}

#[test]
fn search_measures_term_rarity_within_the_filtered_tasks() {
    let trail = session();
    let parent = create(&trail, "Parent", "");
    let child = |body| {
        trail.json(&[
            "task",
            "create",
            "-p",
            "APP",
            "-t",
            "Child",
            "--parent",
            id(&parent),
            "--desc",
            body,
        ])
    };
    let pickup = |task: Value| trail.json(&["task", "pickup", id(&task)]);
    let common: Vec<_> = (0..3).map(|_| pickup(child("pulsar pulsar"))).collect();
    let rare = pickup(child("quasar inquiry"));
    for _ in 0..4 {
        child("quasar quasar");
    }
    pickup(create(&trail, "Other parent", "quasar quasar"));

    let rows = trail.json(&[
        "task",
        "list",
        "-p",
        "APP",
        "-s",
        "in_progress",
        "--parent",
        id(&parent),
        "-q",
        "pulsar quasar",
    ]);

    let mut matches: Vec<_> = common.iter().map(|task| current(&trail, task)).collect();
    sort_by_key(&mut matches);
    matches.insert(0, current(&trail, &rare));
    assert_eq!(rows, json!(matches));
}

#[test]
fn search_combines_text_with_the_project_filter() {
    let trail = session();
    trail.ok(&["project", "create", "OPS", "--name", "Operations"]);
    let matching = create(&trail, "Item", "pipeline");
    trail.ok(&["task", "create", "-p", "OPS", "-t", "Pipeline"]);
    create(&trail, "Other item", "Unrelated");

    let rows = trail.json(&["task", "list", "-q", "pipeline", "-p", "APP"]);

    assert_eq!(rows, json!([current(&trail, &matching)]));
}

#[test]
fn text_search_in_a_bare_repository_includes_current_metadata() {
    let fixture = Fixture::new();
    let dir = fixture.bare_repo("bare");
    let trail = Trail { fixture, dir };
    trail.ok(&["init"]);
    trail.ok(&["project", "create", "APP", "--name", "App"]);
    let task = create(&trail, "Dropped", "");
    let dropped = trail.json(&["task", "complete", id(&task), "--resolution", "WONTFIX"]);
    create(&trail, "Retained", "");
    assert!(!trail.dir.join(".trail").exists());

    let rows = trail.json(&["task", "list", "-q", "wontfix"]);

    assert_eq!(rows, json!([current(&trail, &dropped)]));
}

#[test]
fn search_imports_a_hand_edit_before_matching() {
    let trail = session();
    let task = create(&trail, "Item", "Original magnesium text");
    let path = trail
        .dir
        .join(format!(".trail/tasks/APP/{}.md", key(&task)));
    let file = fs::read_to_string(&path).unwrap();
    fs::write(
        path,
        file.replace("Original magnesium text", "Revised titanium text"),
    )
    .unwrap();

    let rows = trail.json(&["task", "list", "-q", "titanium"]);

    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(id(&rows[0]), id(&task));
    assert_eq!(rows[0]["body"], "Revised titanium text");
    assert_eq!(trail.json(&["task", "list", "-q", "magnesium"]), json!([]));
}

#[test]
fn text_search_without_words_has_no_matches() {
    let trail = session();
    create(&trail, "Item", "...");

    let rows = trail.json(&["task", "list", "-q", "..."]);

    assert_eq!(rows, json!([]));
}

#[test]
fn case_insensitive_regex_search_matches_canonical_markdown_in_list_order() {
    let trail = session();
    let first = create(&trail, "Café: Restart", "");
    create(&trail, "Other item", "Café: Restart or retry");
    let second = create(&trail, "Café: Retry", "");
    let first = current(&trail, &first);
    let path = trail
        .dir
        .join(format!(".trail/tasks/APP/{}.md", key(&first)));
    let text = fs::read_to_string(path).unwrap();
    assert!(text.lines().any(|line| line == r#"title: "Café: Restart""#));

    let rows = trail.json(&[
        "task",
        "list",
        "--regex",
        "-q",
        r#"(?m)^title: "CAFÉ: re(?:start|try)"$"#,
    ]);

    let ordinary = trail.json(&["task", "list"]);
    let expected: Vec<_> = ordinary
        .as_array()
        .unwrap()
        .iter()
        .filter(|task| [id(&first), id(&second)].contains(&id(task)))
        .collect();
    assert_eq!(rows, json!(expected));
}

#[test]
fn search_requires_a_value_and_regex_requires_search() {
    let trail = Trail::default();
    for args in [
        &["task", "list", "--regex"][..],
        &["task", "list", "--search", ""],
        &["task", "list", "--regex", "--search", ""],
    ] {
        let run = trail.run(args);

        assert_eq!(run.code, 2, "{args:?}: {}", run.stderr);
        assert_eq!(run.stdout, "");
        assert!(run.stderr.contains("--search <TEXT>"), "{}", run.stderr);
    }
}

#[test]
fn invalid_regex_reports_the_pattern_error_before_opening_trail_data() {
    let trail = Trail::default();

    let run = trail.run(&["task", "list", "-f", "json", "-q", "(", "--regex"]);

    assert_eq!(run.code, 2, "{}", run.stderr);
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr
            .starts_with("error: invalid value '(' for '--search <TEXT>':"),
        "{}",
        run.stderr
    );
    assert!(run.stderr.contains("unclosed group"), "{}", run.stderr);
}
