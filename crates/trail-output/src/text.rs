use trail_commands::{
    Change, ConflictSides, ConflictTarget, ConflictView, Detail, Envelope, FieldValue, Label,
    ProjectView, Set, SyncReport, TaskView,
};
use trail_jcs::Value;
use trail_layout::RemoteName;
use trail_payload::ConflictPart;
use trail_payload::RelationType;
use trail_schema::{Schema, fields};

use crate::{field, json, relations};

pub fn synced(report: &SyncReport) -> String {
    let from = remotes(&report.fetched);
    let brought = if report.joined {
        format!("Joined the Trail data on {from}.")
    } else if report.integrated == 0 {
        format!("Trail data is up to date with {from}.")
    } else {
        format!("Synced Trail data with {from}.")
    };
    let Some(destination) = &report.pushed_to else {
        return brought;
    };
    let shared = if report.pushed == 0 {
        format!("Git remote `{destination}` already has this Trail data.")
    } else {
        format!("Pushed Trail data to Git remote `{destination}`.")
    };
    format!("{brought}\n{shared}")
}

/// ``Git remote `a` ``, or ``Git remotes `a` and `b` ``.
fn remotes(names: &[RemoteName]) -> String {
    let quoted: Vec<_> = names.iter().map(|name| format!("`{name}`")).collect();
    match quoted.as_slice() {
        [others @ .., last] if others.len() > 1 => {
            format!("Git remotes {}, and {last}", others.join(", "))
        }
        [first, second] => format!("Git remotes {first} and {second}"),
        names => format!("Git remote {}", names.concat()),
    }
}

pub fn task(task: &TaskView, schema: &Schema) -> String {
    let stored = |name| field(&task.fields, &name).map(shown);
    let relations: Vec<_> = relations(task, schema)
        .into_iter()
        .map(|(relation, peers)| {
            let line = (!peers.is_empty()).then(|| peers.join(", "));
            (relation_label(&relation), line)
        })
        .collect();
    let mut facts = vec![
        ("Status", stored(fields::STATUS)),
        ("Priority", stored(fields::PRIORITY)),
        ("Resolution", stored(fields::RESOLUTION)),
        ("Kind", task.kind.clone()),
        ("Project", task.project.as_ref().map(Label::full)),
        ("Parent", task.parent.as_ref().map(Label::full)),
    ];
    facts.extend(
        relations
            .iter()
            .map(|(label, line)| (label.as_str(), line.clone())),
    );
    facts.extend([
        ("Assignee", task.assignee.as_ref().map(identity)),
        ("Reporter", task.reporter.as_ref().map(identity)),
        ("Created", task.created_at.map(|time| time.to_string())),
        ("Updated", task.updated_at.map(|time| time.to_string())),
    ]);
    page(
        format!(
            "{}: {}",
            task.key,
            stored(fields::TITLE).unwrap_or_default()
        ),
        facts,
        &task.body,
    )
}

/// `blocked_by` as `Blocked by`.
fn relation_label(relation: &RelationType) -> String {
    let mut label = relation.as_str().replace('_', " ");
    if let Some(first) = label.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    label
}

pub fn task_show(view: &TaskView, schema: &Schema) -> String {
    let mut text = task(view, schema);
    if !view.conflicts.is_empty() {
        text.push_str("\n\nConflicts:");
        for open in &view.conflicts {
            for line in shown_conflict(open) {
                text.push_str("\n  ");
                text.push_str(&line);
            }
        }
    }
    text
}

fn shown_conflict(view: &ConflictView) -> Vec<String> {
    match view {
        ConflictView::Field { name, values } => sides(name.as_str(), values, field_value),
        ConflictView::Body(values) => sides("Body", values, |value| Some(value.clone())),
    }
}

fn sides<T>(
    name: &str,
    values: &ConflictSides<T>,
    show: impl Fn(&T) -> Option<String>,
) -> Vec<String> {
    let base = member("Base", show(&values.base).as_deref());
    let sides =
        values.sides.iter().enumerate().flat_map(|(index, value)| {
            member(&format!("Side {}", index + 1), show(value).as_deref())
        });
    [name.to_owned()]
        .into_iter()
        .chain(
            base.into_iter()
                .chain(sides)
                .map(|line| format!("  {line}")),
        )
        .collect()
}

pub fn tasks(tasks: &[TaskView]) -> String {
    let rows = tasks
        .iter()
        .map(|task| {
            let stored = |name| field(&task.fields, &name).map(shown).unwrap_or_default();
            vec![
                task.key.clone(),
                task.kind.clone().unwrap_or_default(),
                stored(fields::STATUS),
                stored(fields::PRIORITY),
                stored(fields::TITLE),
            ]
        })
        .collect();
    table(rows, "No tasks found.")
}

pub fn history(changes: &[Change]) -> String {
    changes.iter().map(change).collect::<Vec<_>>().join("\n\n")
}

fn change(change: &Change) -> String {
    let heading = heading(&change.envelope);
    let mut lines = effects(&change.detail);
    match change.resolves.len() {
        0 => {}
        1 => lines.push("Resolved a conflict".to_owned()),
        count => lines.push(format!("Resolved {count} conflicts")),
    }
    [heading]
        .into_iter()
        .chain(lines)
        .collect::<Vec<_>>()
        .join("\n  ")
}

/// The lines that say what a change did, without their indentation.
fn effects(detail: &Detail) -> Vec<String> {
    match detail {
        Detail::Created(sets) => ["Created the task".to_owned()]
            .into_iter()
            .chain(sets.iter().flat_map(set))
            .collect(),
        Detail::Sets(sets) => sets.iter().flat_map(set).collect(),
        Detail::Conflict(target) => vec![conflict(target)],
    }
}

fn conflict(target: &ConflictTarget) -> String {
    let part = match &target.part {
        ConflictPart::Field(name) => name.as_str(),
        ConflictPart::Body => "body",
    };
    format!("Recorded a conflict: {} {part}", target.task.full())
}

fn heading(envelope: &Envelope) -> String {
    let mut heading = format!("{}  {}", envelope.time, envelope.source.as_str());
    if let Some(author) = &envelope.author {
        heading = format!("{heading}  {}", identity(author));
    }
    heading
}

fn set(set: &Set) -> Vec<String> {
    match set {
        Set::Field { name, value } => member(name.as_str(), field_value(value).as_deref()),
        Set::UnsetField(field) => member(field.as_str(), None),
        Set::Body(body) => member("body", Some(body.as_str()).filter(|body| !body.is_empty())),
        Set::Relation {
            relation,
            peer,
            held,
        } => {
            let verb = if *held { "Added" } else { "Removed" };
            vec![format!("{verb} {} {}", relation.as_str(), peer.full())]
        }
        Set::Placement {
            project,
            kind,
            parent,
        } => [
            member("project", Some(&project.full())),
            member("kind", Some(kind)),
            member("parent", parent.as_ref().map(Label::full).as_deref()),
        ]
        .concat(),
    }
}

/// `name: value`, or the lines of a value that has several below the name.
fn member(name: &str, value: Option<&str>) -> Vec<String> {
    match value {
        None => vec![format!("{name}: (none)")],
        Some(value) if value.contains('\n') => [format!("{name}:")]
            .into_iter()
            .chain(
                value
                    .trim_end_matches('\n')
                    .split('\n')
                    .map(|line| format!("  {line}")),
            )
            .collect(),
        Some(value) => vec![format!("{name}: {value}")],
    }
}

pub fn project(project: &ProjectView) -> String {
    let stored = |name| field(&project.fields, &name).map(shown);
    page(
        format!(
            "{}: {}",
            project_key(project),
            stored(fields::NAME).unwrap_or_default()
        ),
        [
            ("Description", stored(fields::DESCRIPTION)),
            ("When to read", stored(fields::WHEN_TO_READ)),
            ("Status", stored(fields::STATUS)),
            ("Created", project.created_at.map(|time| time.to_string())),
            ("Updated", project.updated_at.map(|time| time.to_string())),
        ],
        &project.body,
    )
}

pub fn projects(projects: &[ProjectView]) -> String {
    let rows = projects
        .iter()
        .map(|project| {
            let stored = |name| field(&project.fields, &name).map(shown);
            let summary = [stored(fields::NAME), stored(fields::DESCRIPTION)]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" - ");
            vec![project_key(project), summary]
        })
        .collect();
    table(rows, "No projects found.")
}

fn project_key(project: &ProjectView) -> String {
    project
        .key
        .as_ref()
        .map_or_else(|| project.id.to_string(), ToString::to_string)
}

/// A heading, the facts that have a value (labels line up across all of them), and the body after a blank line.
fn page<'a>(
    heading: String,
    facts: impl IntoIterator<Item = (&'a str, Option<String>)>,
    body: &str,
) -> String {
    let facts: Vec<_> = facts.into_iter().collect();
    let width = facts
        .iter()
        .map(|(label, _)| label.len())
        .max()
        .unwrap_or(0)
        + ": ".len();
    let mut lines = vec![heading];
    for (label, value) in facts {
        if let Some(value) = value {
            lines.push(format!("{:<width$}{value}", format!("{label}:")));
        }
    }
    if !body.is_empty() {
        lines.push(String::new());
        lines.push(body.trim_end_matches('\n').to_owned());
    }
    lines.join("\n")
}

/// Pads every column but the last to the widest cell of its column.
fn table(rows: Vec<Vec<String>>, empty: &str) -> String {
    let Some(columns) = rows.first().map(Vec::len) else {
        return empty.to_owned();
    };
    let widths: Vec<usize> = (0..columns)
        .map(|column| rows.iter().map(|row| row[column].len()).max().unwrap_or(0))
        .collect();
    rows.iter()
        .map(|row| {
            row.iter()
                .zip(&widths)
                .map(|(cell, width)| format!("{cell:<width$}"))
                .collect::<Vec<_>>()
                .join("  ")
                .trim_end()
                .to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn field_value(value: &FieldValue) -> Option<String> {
    match value {
        FieldValue::Identity(label) => Some(identity(label)),
        FieldValue::Value(Value::Null) => None,
        FieldValue::Value(value) => Some(shown(value)),
    }
}

fn identity(label: &Label) -> String {
    match &label.name {
        Some(name) => format!("{name} ({})", label.id),
        None => label.id.to_string(),
    }
}

fn shown(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => json::convert(other).to_string(),
    }
}
