use std::{collections::BTreeMap, path::Path};

use serde_json::{Map, Value as Json, json};
use trail_commands::{
    Change, ConflictSides, ConflictTarget, ConflictView, Detail, FieldValue, Label, ProjectView,
    Set, SyncReport, TaskView,
};
use trail_jcs::Value;
use trail_layout::RemoteName;
use trail_payload::{ConflictPart, FieldName, Part};

use crate::{field, relations};

pub fn initialized(repository: &Path) -> Json {
    json!({"path": repository.display().to_string()})
}

pub fn synced(report: &SyncReport) -> Json {
    let fetched: Vec<_> = report.fetched.iter().map(RemoteName::as_str).collect();
    let mut shown = Map::from_iter([
        ("fetched".to_owned(), json!(fetched)),
        ("joined".to_owned(), json!(report.joined)),
        ("integrated".to_owned(), json!(report.integrated)),
        ("pushed".to_owned(), json!(report.pushed)),
    ]);
    if let Some(destination) = &report.pushed_to {
        shown.insert("pushed_to".to_owned(), json!(destination.as_str()));
    }
    Json::Object(shown)
}

pub fn task(task: &TaskView) -> Json {
    let mut shown = json!({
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
        "created_at": task.created_at.map(|time| time.to_string()),
        "updated_at": task.updated_at.map(|time| time.to_string()),
    });
    for (relation, peers) in relations(task) {
        shown[relation.as_str()] = json!(peers);
    }
    shown
}

pub fn task_show(view: &TaskView) -> Json {
    let mut shown = task(view);
    shown["conflicts"] = Json::Array(view.conflicts.iter().map(open_conflict).collect());
    shown
}

fn open_conflict(view: &ConflictView) -> Json {
    let mut output = match view {
        ConflictView::Field { values, .. } => conflict_sides(values, field_value),
        ConflictView::Body(values) => conflict_sides(values, |body| json!(body)),
    };
    output["part"] = part_name(&view.part());
    output
}

fn part_name(part: &ConflictPart) -> Json {
    Json::String(Part::from(part).to_string())
}

fn conflict_sides<T>(values: &ConflictSides<T>, show: impl Fn(&T) -> Json) -> Json {
    json!({
        "kind": "concurrent",
        "ids": values.ids.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "base": show(&values.base),
        "sides": values.sides.iter().map(show).collect::<Vec<_>>(),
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
        "created_at": project.created_at.map(|time| time.to_string()),
        "updated_at": project.updated_at.map(|time| time.to_string()),
    })
}

pub fn change(change: &Change) -> Json {
    let (sets, conflict) = match &change.detail {
        Detail::Created(sets) | Detail::Sets(sets) => (&sets[..], Json::Null),
        Detail::Conflict(target) => (&[][..], conflict(target)),
    };
    let envelope = &change.envelope;
    json!({
        "id": change.id.to_string(),
        "op": change.op,
        "source": envelope.source.as_str(),
        "author": envelope.author.as_ref().map(identity),
        "time": envelope.time.to_string(),
        "set": Json::Object(sets.iter().flat_map(set).collect()),
        "conflict": conflict,
        "resolves": change.resolves.iter().map(ToString::to_string).collect::<Vec<_>>(),
    })
}

fn conflict(target: &ConflictTarget) -> Json {
    json!({"kind": "concurrent", "targets": [{"task": target.task.full(), "part": part_name(&target.part)}]})
}

/// The members of `set`, named as `task show` names them.
fn set(set: &Set) -> Vec<(String, Json)> {
    match set {
        Set::Field { name, value } => vec![(name.as_str().to_owned(), field_value(value))],
        Set::Body(body) => vec![("body".to_owned(), json!(body))],
        Set::Relation {
            relation,
            peer,
            held,
        } => {
            let direction = if *held { "added" } else { "removed" };
            vec![(
                relation.as_str().to_owned(),
                json!({direction: peer.full()}),
            )]
        }
        Set::Placement {
            project,
            kind,
            parent,
        } => vec![
            ("project".to_owned(), json!(project.full())),
            ("kind".to_owned(), json!(kind)),
            ("parent".to_owned(), json!(parent.as_ref().map(Label::full))),
        ],
    }
}

pub fn array(items: impl Iterator<Item = Json>) -> String {
    Json::Array(items.collect()).to_string()
}

fn field_value(value: &FieldValue) -> Json {
    match value {
        FieldValue::Identity(label) => identity(label),
        FieldValue::Value(value) => convert(value),
    }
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
