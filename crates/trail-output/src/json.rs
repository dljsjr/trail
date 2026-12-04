//! The shape of each result in JSON. A single value that doesn't exist has no
//! key. A collection is always there, as an array or an object that may be empty.

use std::{collections::BTreeMap, path::Path};

use serde::Serialize;
use serde_json::{Map, Value as Json};
use trail_commands::{
    Change, ConflictSides, ConflictTarget, ConflictView, Detail, FieldValue, Label, ProjectView,
    Set, SyncReport, TaskView,
};
use trail_jcs::Value;
use trail_layout::RemoteName;
use trail_payload::{FieldName, Part};
use trail_schema::{Schema, fields};

use crate::{field, relations};

#[derive(Serialize)]
pub struct Initialized {
    path: String,
}

pub fn initialized(repository: &Path) -> Initialized {
    Initialized {
        path: repository.display().to_string(),
    }
}

#[derive(Serialize)]
pub struct Synced<'a> {
    fetched: Vec<&'a str>,
    integrated: usize,
    joined: bool,
    pushed: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pushed_to: Option<&'a str>,
}

pub fn synced(report: &SyncReport) -> Synced<'_> {
    Synced {
        fetched: report.fetched.iter().map(RemoteName::as_str).collect(),
        integrated: report.integrated,
        joined: report.joined,
        pushed: report.pushed,
        pushed_to: report.pushed_to.as_ref().map(RemoteName::as_str),
    }
}

#[derive(Serialize)]
pub struct TaskObject<'a> {
    key: &'a str,
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<Json>,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<Json>,
    #[serde(skip_serializing_if = "Option::is_none")]
    priority: Option<Json>,
    #[serde(skip_serializing_if = "Option::is_none")]
    resolution: Option<Json>,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    project: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    assignee: Option<Identity<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reporter: Option<Identity<'a>>,
    /// One array of task keys for each relation type.
    #[serde(flatten)]
    relations: BTreeMap<String, Vec<String>>,
    body: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    created_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    updated_at: Option<String>,
}

pub fn task<'a>(task: &'a TaskView, schema: &Schema) -> TaskObject<'a> {
    TaskObject {
        key: &task.key,
        id: task.id.to_string(),
        title: stored(&task.fields, &fields::TITLE),
        status: stored(&task.fields, &fields::STATUS),
        priority: stored(&task.fields, &fields::PRIORITY),
        resolution: stored(&task.fields, &fields::RESOLUTION),
        kind: task.kind.as_deref(),
        project: task.project.as_ref().map(Label::full),
        parent: task.parent.as_ref().map(Label::full),
        assignee: task.assignee.as_ref().map(identity),
        reporter: task.reporter.as_ref().map(identity),
        relations: relations(task, schema)
            .into_iter()
            .map(|(relation, peers)| (relation.as_str().to_owned(), peers))
            .collect(),
        body: &task.body,
        created_at: task.created_at.map(|time| time.to_string()),
        updated_at: task.updated_at.map(|time| time.to_string()),
    }
}

#[derive(Serialize)]
pub struct ShownTask<'a> {
    #[serde(flatten)]
    task: TaskObject<'a>,
    conflicts: Vec<OpenConflict<'a>>,
}

pub fn task_show<'a>(view: &'a TaskView, schema: &Schema) -> ShownTask<'a> {
    ShownTask {
        task: task(view, schema),
        conflicts: view.conflicts.iter().map(open_conflict).collect(),
    }
}

#[derive(Serialize)]
struct OpenConflict<'a> {
    kind: &'static str,
    part: String,
    ids: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    base: Option<Shown<'a>>,
    sides: Vec<Side<'a>>,
}

/// One side of a conflict. A side on which the part has no value is `{}`.
#[derive(Serialize)]
struct Side<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<Shown<'a>>,
}

fn open_conflict(view: &ConflictView) -> OpenConflict<'_> {
    let part = Part::from(&view.part()).to_string();
    match view {
        ConflictView::Field { values, .. } => conflict_sides(part, values, shown),
        ConflictView::Body(values) => conflict_sides(part, values, |body| Some(Shown::Body(body))),
    }
}

fn conflict_sides<'a, T>(
    part: String,
    values: &'a ConflictSides<T>,
    show: impl Fn(&'a T) -> Option<Shown<'a>>,
) -> OpenConflict<'a> {
    OpenConflict {
        kind: "concurrent",
        part,
        ids: values.ids.iter().map(ToString::to_string).collect(),
        base: show(&values.base),
        sides: values
            .sides
            .iter()
            .map(|side| Side { value: show(side) })
            .collect(),
    }
}

#[derive(Serialize)]
pub struct ProjectObject<'a> {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<Json>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<Json>,
    #[serde(skip_serializing_if = "Option::is_none")]
    when_to_read: Option<Json>,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<Json>,
    body: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    created_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    updated_at: Option<String>,
}

pub fn project(project: &ProjectView) -> ProjectObject<'_> {
    ProjectObject {
        id: project.id.to_string(),
        key: project.key.as_ref().map(ToString::to_string),
        name: stored(&project.fields, &fields::NAME),
        description: stored(&project.fields, &fields::DESCRIPTION),
        when_to_read: stored(&project.fields, &fields::WHEN_TO_READ),
        status: stored(&project.fields, &fields::STATUS),
        body: &project.body,
        created_at: project.created_at.map(|time| time.to_string()),
        updated_at: project.updated_at.map(|time| time.to_string()),
    }
}

#[derive(Serialize)]
pub struct ChangeObject<'a> {
    id: String,
    op: &'a str,
    source: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    author: Option<Identity<'a>>,
    time: String,
    /// The values that the change sets, named as `task show` names them.
    set: BTreeMap<&'a str, SetValue<'a>>,
    /// The fields that the change leaves without a value.
    unset: Vec<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    conflict: Option<RecordedConflict>,
    resolves: Vec<String>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum SetValue<'a> {
    Field(Shown<'a>),
    Text(String),
    Relation(Direction),
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Direction {
    Added(String),
    Removed(String),
}

#[derive(Serialize)]
struct RecordedConflict {
    kind: &'static str,
    targets: [ConflictedPart; 1],
}

#[derive(Serialize)]
struct ConflictedPart {
    task: String,
    part: String,
}

pub fn change(change: &Change) -> ChangeObject<'_> {
    let (sets, conflict) = match &change.detail {
        Detail::Created(sets) | Detail::Sets(sets) => (&sets[..], None),
        Detail::Conflict(target) => (&[][..], Some(recorded(target))),
    };
    let mut set = BTreeMap::new();
    let mut unset = Vec::new();
    for change in sets {
        match change {
            Set::Field { name, value } => match shown(value) {
                Some(value) => {
                    set.insert(name.as_str(), SetValue::Field(value));
                }
                None => unset.push(name.as_str()),
            },
            Set::UnsetField(field) => unset.push(field.as_str()),
            Set::Body(body) => {
                set.insert("body", SetValue::Text(body.clone()));
            }
            Set::Relation {
                relation,
                peer,
                held,
            } => {
                let direction = if *held {
                    Direction::Added(peer.full())
                } else {
                    Direction::Removed(peer.full())
                };
                set.insert(relation.as_str(), SetValue::Relation(direction));
            }
            Set::Placement {
                project,
                kind,
                parent,
            } => {
                set.insert("project", SetValue::Text(project.full()));
                set.insert("kind", SetValue::Text(kind.clone()));
                if let Some(parent) = parent {
                    set.insert("parent", SetValue::Text(parent.full()));
                }
            }
        }
    }
    let envelope = &change.envelope;
    ChangeObject {
        id: change.id.to_string(),
        op: &change.op,
        source: envelope.source.as_str(),
        author: envelope.author.as_ref().map(identity),
        time: envelope.time.to_string(),
        set,
        unset,
        conflict,
        resolves: change.resolves.iter().map(ToString::to_string).collect(),
    }
}

fn recorded(target: &ConflictTarget) -> RecordedConflict {
    RecordedConflict {
        kind: "concurrent",
        targets: [ConflictedPart {
            task: target.task.full(),
            part: Part::from(&target.part).to_string(),
        }],
    }
}

/// A value of a field or of a body.
#[derive(Serialize)]
#[serde(untagged)]
enum Shown<'a> {
    Identity(Identity<'a>),
    Stored(Json),
    Body(&'a str),
}

/// What a field's value shows as, if it is one.
fn shown(value: &FieldValue) -> Option<Shown<'_>> {
    match value {
        FieldValue::Identity(label) => Some(Shown::Identity(identity(label))),
        FieldValue::Value(Value::Null) => None,
        FieldValue::Value(value) => Some(Shown::Stored(convert(value))),
    }
}

#[derive(Serialize)]
struct Identity<'a> {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
}

fn identity(label: &Label) -> Identity<'_> {
    Identity {
        id: label.id.to_string(),
        name: label.name.as_deref(),
    }
}

pub fn convert(value: &Value) -> Json {
    match value {
        Value::Null => Json::Null,
        Value::Bool(flag) => Json::Bool(*flag),
        Value::Number(number) => number
            .as_safe_integer()
            .map_or_else(|| Json::from(number.as_f64()), Json::from),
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

fn stored(fields: &BTreeMap<FieldName, Value>, name: &FieldName) -> Option<Json> {
    field(fields, name)
        .filter(|value| !matches!(value, Value::Null))
        .map(convert)
}
