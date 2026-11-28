use serde_json::json;

use crate::Trail;

const CREATE: [&str; 9] = [
    "project",
    "create",
    "APP",
    "--name",
    "App",
    "--description",
    "Test project",
    "--when-to-read",
    "Tests",
];

#[test]
fn project_create_prints_the_project() {
    let trail = Trail::initialized();

    let stdout = trail.ok(&CREATE);

    assert!(stdout.starts_with("APP: App\nDescription:  Test project\nWhen to read: Tests\n"));
}

#[test]
fn project_create_prints_the_project_in_json() {
    let trail = Trail::initialized();

    let project = trail.json(&CREATE);

    assert_eq!(project["key"], "APP");
    assert_eq!(project["name"], "App");
    assert_eq!(project["description"], "Test project");
    assert_eq!(project["when_to_read"], "Tests");
}

#[test]
fn project_list_and_show_read_what_create_wrote() {
    let trail = Trail::initialized();
    assert_eq!(trail.ok(&["project", "list"]), "No projects found.\n");
    trail.ok(&["project", "create", "BUG", "--name", "Bugs"]);
    trail.ok(&CREATE);

    assert_eq!(
        trail.ok(&["project", "list"]),
        "APP  App - Test project\nBUG  Bugs\n"
    );
    assert!(
        trail
            .ok(&["project", "show", "BUG"])
            .starts_with("BUG: Bugs\n")
    );
    let listed = trail.json(&["project", "list"]);
    let mut keys: Vec<_> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["key"].clone())
        .collect();
    keys.sort_by_key(|key| key.as_str().unwrap().to_owned());
    assert_eq!(keys, [json!("APP"), json!("BUG")]);
    assert_eq!(trail.json(&["project", "show", "APP"])["name"], "App");
}
