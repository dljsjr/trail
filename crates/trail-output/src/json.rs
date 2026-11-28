use std::{collections::BTreeMap, path::Path};

use serde_json::{Map, Value as Json, json};
use trail_board::{Label, ProjectView, TaskView};
use trail_jcs::Value;
use trail_payload::FieldName;

use crate::field;

pub fn initialized(repository: &Path) -> Json {
    json!({"path": repository.display().to_string()})
}

pub fn task(task: &TaskView) -> Json {
    json!({
        "key": task.key,
        "id": task.id.to_string(),
        "title": stored(&task.fields, "title"),
        "status": stored(&task.fields, "status"),
        "priority": stored(&task.fields, "priority"),
        "resolution": stored(&task.fields, "resolution"),
        "kind": task.kind,
        "project": task.project.as_ref().map(Label::full),
        "parent": task.parent.as_ref().map(Label::full),
        "assignee": task.assignee.as_ref().map(identity),
        "reporter": task.reporter.as_ref().map(identity),
        "body": task.body,
        "created_at": task.created_at.map(trail_timestamp::utc),
        "updated_at": task.updated_at.map(trail_timestamp::utc),
        "holds_newer_data": task.holds_newer_data,
    })
}

pub fn project(project: &ProjectView) -> Json {
    json!({
        "id": project.id.to_string(),
        "key": project.key.as_ref().map(ToString::to_string),
        "name": stored(&project.fields, "name"),
        "description": stored(&project.fields, "description"),
        "when_to_read": stored(&project.fields, "when_to_read"),
        "status": stored(&project.fields, "status"),
        "body": project.body,
        "created_at": project.created_at.map(trail_timestamp::utc),
        "updated_at": project.updated_at.map(trail_timestamp::utc),
        "holds_newer_data": project.holds_newer_data,
    })
}

pub fn array(items: impl Iterator<Item = Json>) -> String {
    Json::Array(items.collect()).to_string()
}

fn identity(label: &Label) -> Json {
    json!({"id": label.id.to_string(), "name": label.name})
}

pub fn convert(value: &Value) -> Json {
    match value {
        Value::Null => Json::Null,
        Value::Bool(flag) => Json::Bool(*flag),
        Value::Number(number) => number
            .as_safe_integer()
            .map(Json::from)
            .or_else(|| serde_json::Number::from_f64(number.as_f64()).map(Json::Number))
            .expect("a JCS number is finite"),
        Value::String(text) => Json::String(text.clone()),
        Value::Array(items) => Json::Array(items.iter().map(convert).collect()),
        Value::Object(object) => Json::Object(
            object
                .iter()
                .map(|(name, member)| (name.to_owned(), convert(member)))
                .collect::<Map<_, _>>(),
        ),
    }
}

fn stored(fields: &BTreeMap<FieldName, Value>, name: &str) -> Json {
    field(fields, name).map_or(Json::Null, convert)
}
