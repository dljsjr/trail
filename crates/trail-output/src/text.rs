use trail_board::{
    Change, ConflictTarget, Content, Detail, Envelope, FieldValue, Label, ProjectView, Set,
    TargetPart, TaskView,
};
use trail_jcs::Value;
use trail_payload::ConflictKind;

use crate::{field, json, part_name};

pub fn task(task: &TaskView) -> String {
    let stored = |name| field(&task.fields, name).map(shown);
    page(
        format!(
            "{}: {}",
            task.key,
            mark_newer_data(stored("title").unwrap_or_default(), task.holds_newer_data)
        ),
        [
            ("Status", stored("status")),
            ("Priority", stored("priority")),
            ("Resolution", stored("resolution")),
            ("Kind", task.kind.clone()),
            ("Project", task.project.as_ref().map(Label::full)),
            ("Parent", task.parent.as_ref().map(Label::full)),
            ("Assignee", task.assignee.as_ref().map(identity)),
            ("Reporter", task.reporter.as_ref().map(identity)),
            ("Created", task.created_at.map(trail_timestamp::utc)),
            ("Updated", task.updated_at.map(trail_timestamp::utc)),
        ],
        &task.body,
    )
}

pub fn tasks(tasks: &[TaskView]) -> String {
    let rows = tasks
        .iter()
        .map(|task| {
            let stored = |name| field(&task.fields, name).map(shown).unwrap_or_default();
            vec![
                task.key.clone(),
                task.kind.clone().unwrap_or_default(),
                stored("status"),
                stored("priority"),
                mark_newer_data(stored("title"), task.holds_newer_data),
            ]
        })
        .collect();
    table(rows, "No tasks found.")
}

pub fn history(changes: &[Change]) -> String {
    changes.iter().map(change).collect::<Vec<_>>().join("\n\n")
}

fn change(change: &Change) -> String {
    let newer = || format!("A change from a newer version of Trail: {}", change.op);
    let (heading, mut lines) = match &change.content {
        Content::Understood { envelope, detail } => (heading(envelope), effects(detail)),
        Content::NewerPayload { envelope } => (heading(envelope), vec![newer()]),
        Content::NewerEnvelope => (newer(), Vec::new()),
    };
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
        Detail::Conflict { kind, targets } => vec![conflict(kind, targets)],
    }
}

fn conflict(kind: &ConflictKind, targets: &[ConflictTarget]) -> String {
    let kind = match kind {
        ConflictKind::Concurrent { .. } => String::new(),
        ConflictKind::Rule { rule } => format!(" (rule {rule})"),
        ConflictKind::Other { kind, .. } => format!(" (kind {})", kind.as_str()),
    };
    let targets: Vec<String> = targets
        .iter()
        .map(|ConflictTarget { task, part }| {
            let target = format!("{} {}", task.full(), part_name(part));
            match part {
                TargetPart::Relation { peer, .. } => format!("{target} {}", peer.full()),
                _ => target,
            }
        })
        .collect();
    format!("Recorded a conflict{kind}: {}", targets.join(", "))
}

fn heading(envelope: &Envelope) -> String {
    let mut heading = format!(
        "{}  {}",
        trail_timestamp::utc(envelope.time),
        envelope.source.as_str()
    );
    if let Some(author) = &envelope.author {
        heading = format!("{heading}  {}", identity(author));
    }
    heading
}

fn set(set: &Set) -> Vec<String> {
    match set {
        Set::Field { name, value } => {
            let value = match value {
                FieldValue::Identity(label) => Some(identity(label)),
                FieldValue::Value(Value::Null) => None,
                FieldValue::Value(value) => Some(shown(value)),
            };
            member(name.as_str(), value.as_deref())
        }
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
    let stored = |name| field(&project.fields, name).map(shown);
    page(
        format!(
            "{}: {}",
            project_key(project),
            mark_newer_data(stored("name").unwrap_or_default(), project.holds_newer_data)
        ),
        [
            ("Description", stored("description")),
            ("When to read", stored("when_to_read")),
            ("Status", stored("status")),
            ("Created", project.created_at.map(trail_timestamp::utc)),
            ("Updated", project.updated_at.map(trail_timestamp::utc)),
        ],
        &project.body,
    )
}

pub fn projects(projects: &[ProjectView]) -> String {
    let rows = projects
        .iter()
        .map(|project| {
            let stored = |name| field(&project.fields, name).map(shown);
            let summary = [stored("name"), stored("description")]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" - ");
            vec![
                project_key(project),
                mark_newer_data(summary, project.holds_newer_data),
            ]
        })
        .collect();
    table(rows, "No projects found.")
}

fn mark_newer_data(mut label: String, holds_newer_data: bool) -> String {
    if holds_newer_data {
        label.push_str(" [has changes from a newer version of Trail]");
    }
    label
}

fn project_key(project: &ProjectView) -> String {
    project
        .key
        .as_ref()
        .map_or_else(|| project.id.to_string(), ToString::to_string)
}

/// A heading, the facts that have a value (labels line up across all of them), and the body after a blank line.
fn page<const N: usize>(heading: String, facts: [(&str, Option<String>); N], body: &str) -> String {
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
