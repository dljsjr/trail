use serde_json::{Value, json};
use trail_output::Format;

use crate::{USER_ID, project};

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn a_project_in_json_has_one_member_per_fact() {
    assert_eq!(
        parse(&Format::Json.project(&project())),
        json!({
            "id": USER_ID,
            "key": "APP",
            "name": "App",
            "description": "Test project",
            "when_to_read": "Tests",
            "status": null,
            "body": "",
            "created_at": "2026-11-30T00:53:20.123Z",
            "updated_at": "2026-11-30T00:53:20.123Z",
            "holds_newer_data": false,
        })
    );
}

#[test]
fn a_project_with_newer_data_is_marked_in_show_and_list() {
    let mut project = project();
    project.holds_newer_data = true;

    let text = Format::Text.project(&project);
    let text_list = Format::Text.projects(std::slice::from_ref(&project));
    assert_eq!(
        text.lines().next().unwrap(),
        "APP: App [has changes from a newer version of Trail]"
    );
    assert!(
        text_list.ends_with("Test project [has changes from a newer version of Trail]"),
        "{text_list}"
    );
    assert_eq!(
        parse(&Format::Json.project(&project))["holds_newer_data"],
        json!(true)
    );
    assert_eq!(
        parse(&Format::Json.projects(&[project]))[0]["holds_newer_data"],
        json!(true)
    );
}

#[test]
fn a_project_in_text_lists_its_facts_and_omits_unset_ones() {
    assert_eq!(
        Format::Text.project(&project()),
        "\
APP: App
Description:  Test project
When to read: Tests
Created:      2026-11-30T00:53:20.123Z
Updated:      2026-11-30T00:53:20.123Z"
    );
}

#[test]
fn a_project_list_has_one_row_or_object_per_project() {
    let mut other = project();
    other.key = Some("BUG".parse().unwrap());
    other.fields.insert(
        "name".parse().unwrap(),
        trail_jcs::Value::String("Bugs".into()),
    );
    other.fields.remove(&"description".parse().unwrap());

    assert_eq!(
        Format::Text.projects(&[project(), other.clone()]),
        "\
APP  App - Test project
BUG  Bugs"
    );
    assert_eq!(Format::Text.projects(&[]), "No projects found.");
    let listed = parse(&Format::Json.projects(&[project(), other]));
    assert_eq!(listed[1]["key"], json!("BUG"));
    assert_eq!(listed[1]["description"], json!(null));
    assert_eq!(parse(&Format::Json.projects(&[])), json!([]));
}
