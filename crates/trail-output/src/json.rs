//! The shape of each result in JSON. A single value that doesn't exist has no
//! key. A collection is always there, as an array or an object that may be empty.

use std::{borrow::Cow, collections::BTreeMap, path::Path};

use serde::Serialize;
use serde_json::{Map, Value as Json};
use trail_commands::SyncReport;
use trail_history::{Change, ConflictTarget, Detail, Set};
use trail_jcs::Value;
use trail_layout::RemoteName;
use trail_one_line::OneLine;
use trail_payload::Part;
use trail_schema::{ProjectStatus, Schema, TaskResolution};
use trail_views::{
    ConflictSides, ConflictView, FieldValue, Label, ParentLabel, ProjectView, RuleConflict,
    TaskSummary, TaskView,
};

use crate::relations;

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
        fetched: report.fetched().map(RemoteName::as_str).collect(),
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
    title: &'a str,
    status: &'a str,
    priority: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    resolution: Option<&'a str>,
    kind: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    project: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<String>,
    assignee: Identity<'a>,
    reporter: Identity<'a>,
    /// One array of task keys for each relation type.
    #[serde(flatten)]
    relations: BTreeMap<String, Vec<String>>,
    body: &'a str,
    created_at: String,
    updated_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    divergent: Option<Divergence>,
}

#[derive(Serialize)]
struct Divergence {
    kind: &'static str,
    tasks: Vec<String>,
}

pub fn task<'a>(task: &'a TaskSummary, schema: &Schema) -> TaskObject<'a> {
    TaskObject {
        key: &task.key,
        id: task.id.to_string(),
        title: task.title.as_str(),
        status: task.status.as_str(),
        priority: task.priority.as_str(),
        resolution: task.resolution.as_ref().map(TaskResolution::as_str),
        kind: task.kind.as_str(),
        project: task.project.as_ref().map(Label::full),
        parent: task.parent.as_ref().map(Label::full),
        assignee: identity(&task.assignee),
        reporter: identity(&task.reporter),
        relations: relations(task, schema)
            .into_iter()
            .map(|(relation, peers)| (relation.as_str().to_owned(), peers))
            .collect(),
        body: &task.body,
        created_at: task.created_at.to_string(),
        updated_at: task.updated_at.to_string(),
        divergent: task.divergent.as_ref().map(|cycle| Divergence {
            kind: "parent_cycle",
            tasks: cycle.tasks().map(|id| id.to_string()).collect(),
        }),
    }
}

#[derive(Serialize)]
pub struct ShownTask<'a> {
    #[serde(flatten)]
    task: TaskObject<'a>,
    conflicts: Vec<OpenConflict<'a>>,
    rule_conflicts: Vec<ShownRuleConflict<'a>>,
}

pub fn task_show<'a>(view: &'a TaskView, schema: &Schema) -> ShownTask<'a> {
    ShownTask {
        task: task(&view.summary, schema),
        conflicts: view.conflicts.iter().map(open_conflict).collect(),
        rule_conflicts: view
            .rule_conflicts
            .iter()
            .map(ShownRuleConflict::from)
            .collect(),
    }
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ShownRuleConflict<'a> {
    OpenSubtask {
        parent: Cow<'a, str>,
        subtask: Cow<'a, str>,
    },
    OpenBlocker {
        task: Cow<'a, str>,
        blocker: Cow<'a, str>,
    },
    Cycle {
        relation: &'a str,
        tasks: Vec<Cow<'a, str>>,
    },
    NestedSubtask {
        parent: Cow<'a, str>,
        subtask: Cow<'a, str>,
    },
    MissingReference {
        task: Cow<'a, str>,
        reference: &'a str,
        target: String,
    },
}

impl<'a> From<&'a RuleConflict> for ShownRuleConflict<'a> {
    fn from(conflict: &'a RuleConflict) -> Self {
        match conflict {
            RuleConflict::OpenSubtask { parent, subtask } => Self::OpenSubtask {
                parent: parent.key_or_id(),
                subtask: subtask.key_or_id(),
            },
            RuleConflict::OpenBlocker { task, blocker } => Self::OpenBlocker {
                task: task.key_or_id(),
                blocker: blocker.key_or_id(),
            },
            RuleConflict::Cycle { relation, tasks } => Self::Cycle {
                relation: relation.as_str(),
                tasks: tasks.iter().map(|task| task.key_or_id()).collect(),
            },
            RuleConflict::NestedSubtask { parent, subtask } => Self::NestedSubtask {
                parent: parent.key_or_id(),
                subtask: subtask.key_or_id(),
            },
            RuleConflict::MissingReference {
                task,
                reference,
                target,
            } => Self::MissingReference {
                task: task.key_or_id(),
                reference: reference.as_str(),
                target: target.to_string(),
            },
        }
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
        ConflictView::Field { values, .. } => {
            conflict_sides(part, values, |value| value.as_ref().map(shown))
        }
        ConflictView::Body(values) => conflict_sides(part, values, |body| Some(Shown::Body(body))),
        ConflictView::Parent(values) => conflict_sides(part, values, |value| {
            Some(match value {
                ParentLabel::Project(project) => Shown::Project {
                    project: project.full(),
                },
                ParentLabel::Parent(parent) => Shown::Parent {
                    parent: parent.full(),
                },
            })
        }),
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
    key: &'a str,
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    when_to_read: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<&'a str>,
    body: &'a str,
    created_at: String,
    updated_at: String,
}

pub fn project(project: &ProjectView) -> ProjectObject<'_> {
    ProjectObject {
        id: project.id.to_string(),
        key: project.key.as_str(),
        name: project.name.as_str(),
        description: project.description.as_ref().map(OneLine::as_str),
        when_to_read: project.when_to_read.as_ref().map(OneLine::as_str),
        status: project.status.as_ref().map(ProjectStatus::as_str),
        body: &project.body,
        created_at: project.created_at.to_string(),
        updated_at: project.updated_at.to_string(),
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
    #[serde(skip_serializing_if = "Option::is_none")]
    provenance: Option<Provenance<'a>>,
    /// The values that the change sets, named as `task show` names them.
    set: BTreeMap<&'a str, SetValue<'a>>,
    /// The fields that the change leaves without a value.
    unset: Vec<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    conflict: Option<RecordedConflict>,
    resolves: Vec<String>,
}

#[derive(Serialize)]
struct Provenance<'a> {
    commit: String,
    path: &'a str,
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
            Set::Field { name, value } => {
                set.insert(name.as_str(), SetValue::Field(shown(value)));
            }
            Set::UnsetField(field) => unset.push(field.as_str()),
            Set::Body(body) => {
                set.insert("body", SetValue::Text(body.clone()));
            }
            Set::Relation {
                relation,
                peer,
                present,
            } => {
                let direction = if *present {
                    Direction::Added(peer.full())
                } else {
                    Direction::Removed(peer.full())
                };
                set.insert(relation.as_str(), SetValue::Relation(direction));
            }
            Set::Project(project) => {
                set.insert("project", SetValue::Text(project.full()));
            }
            Set::Parent(parent) => {
                set.insert("parent", SetValue::Text(parent.full()));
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
        provenance: envelope.provenance.as_ref().map(|source| Provenance {
            commit: source.commit().to_string(),
            path: source.path(),
        }),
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
    Project { project: String },
    Parent { parent: String },
}

fn shown(value: &FieldValue) -> Shown<'_> {
    match value {
        FieldValue::Identity(label) => Shown::Identity(identity(label)),
        FieldValue::Value(value) => Shown::Stored(convert(value)),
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
