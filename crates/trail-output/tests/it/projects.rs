use serde_json::{Value, json};
use trail_output::Format;

use crate::{USER_ID, project};

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn a_project_in_json_has_one_member_per_fact() {
    assert_eq!(
        parse(&Format::Json.project(&project()).unwrap()),
        json!({
            "id": USER_ID,
            "key": "APP",
            "name": "App",
            "description": "Test project",
            "when_to_read": "Tests",
            "body": "",
            "created_at": "2026-11-30T00:53:20.123Z",
            "updated_at": "2026-11-30T00:53:20.123Z",
        })
    );
}

#[test]
fn a_project_in_text_lists_its_facts_and_omits_unset_ones() {
    assert_eq!(
        Format::Text.project(&project()).unwrap(),
        "\
APP: App
Description:  Test project
When to read: Tests
Created:      2026-11-30T00:53:20.123Z
Updated:      2026-11-30T00:53:20.123Z"
    );
}

#[test]
fn a_project_without_optional_facts_still_aligns_the_same_columns() {
    let mut project = project();
    project.description = None;
    project.when_to_read = None;

    assert_eq!(
        Format::Text.project(&project).unwrap(),
        "\
APP: App
Created:      2026-11-30T00:53:20.123Z
Updated:      2026-11-30T00:53:20.123Z"
    );
}

#[test]
fn a_project_list_has_one_row_or_object_per_project() {
    let mut other = project();
    other.key = "BUG".parse().unwrap();
    other.name = "Bugs".parse().unwrap();
    other.description = None;

    let row = |project: trail_views::ProjectView| trail_views::ProjectListRow {
        key: project.key,
        name: project.name,
        description: project.description,
    };
    assert_eq!(
        trail_output::project_rows(&[row(project()), row(other.clone())]),
        "\
APP  App - Test project
BUG  Bugs"
    );
    assert_eq!(trail_output::project_rows(&[]), "No projects found.");
    let listed = parse(&trail_output::project_list_json(&[project(), other]).unwrap());
    assert_eq!(listed[1]["key"], json!("BUG"));
    assert_eq!(listed[1].get("description"), None);
    assert_eq!(
        parse(&trail_output::project_list_json(&[]).unwrap()),
        json!([])
    );
}
