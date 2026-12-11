use trail_commands::SyncReport;
use trail_history::{Change, ConflictTarget, Detail, Envelope, Set};
use trail_jcs::Value;
use trail_layout::RemoteName;
use trail_payload::ConflictPart;
use trail_schema::Schema;
use trail_views::{
    ConflictSides, ConflictView, FieldValue, Label, ProjectListRow, ProjectView, TaskListRow,
    TaskSummary, TaskView,
};

use crate::{json, relations};

pub fn synced(report: &SyncReport) -> String {
    let from = remotes(&report.first_fetched, &report.also_fetched);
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
fn remotes(first: &RemoteName, rest: &[RemoteName]) -> String {
    match rest {
        [] => format!("Git remote `{first}`"),
        [second] => format!("Git remotes `{first}` and `{second}`"),
        [middle @ .., last] => {
            let middle: String = middle.iter().map(|name| format!(", `{name}`")).collect();
            format!("Git remotes `{first}`{middle}, and `{last}`")
        }
    }
}

pub fn task(task: &TaskSummary, schema: &Schema) -> String {
    let (relation_labels, peer_lines): (Vec<_>, Vec<_>) = relations(task, schema)
        .into_iter()
        .map(|(relation, peers)| {
            let line = (!peers.is_empty()).then(|| peers.join(", "));
            (relation.label(), line)
        })
        .unzip();
    let placement = [
        ("Priority", Some(task.priority.as_str().to_owned())),
        (
            "Resolution",
            task.resolution
                .as_ref()
                .map(|word| word.as_str().to_owned()),
        ),
        ("Kind", Some(task.kind.as_str().to_owned())),
        ("Project", task.project.as_ref().map(Label::full)),
        ("Parent", task.parent.as_ref().map(Label::full)),
    ];
    let people_and_times = [
        ("Assignee", Some(task.assignee.full())),
        ("Reporter", Some(task.reporter.full())),
        ("Created", Some(task.created_at.to_string())),
        ("Updated", Some(task.updated_at.to_string())),
    ];
    let facts = placement
        .into_iter()
        .chain(relation_labels.iter().map(String::as_str).zip(peer_lines))
        .chain(people_and_times);
    page(
        format!("{}: {}", task.key, task.title.as_str()),
        ("Status", Some(task.status.as_str().to_owned())),
        facts,
        &task.body,
    )
}

pub fn task_show(view: &TaskView, schema: &Schema) -> String {
    let mut text = task(&view.summary, schema);
    if !view.conflicts.is_empty() {
        text.push_str("\n\nConflicts:");
        for open in &view.conflicts {
            for line in shown_conflict(open) {
                text.push_str("\n  ");
                text.push_str(&line);
            }
        }
    }
    if let Some(cycle) = &view.summary.divergent {
        text.push_str(&format!("\n\nDivergent:\n  {cycle}\n  Hint: Move one of them to a project, for example `trail task move {} --project <key>`.", cycle.first()));
    }
    if !view.rule_conflicts.is_empty() {
        text.push_str("\n\nRule conflicts:");
        for conflict in &view.rule_conflicts {
            text.push_str("\n  ");
            text.push_str(&conflict.to_string());
        }
    }
    text
}

fn shown_conflict(view: &ConflictView) -> Vec<String> {
    match view {
        ConflictView::Field { name, values } => sides(name.as_str(), values, |value| {
            value.as_ref().map(field_value)
        }),
        ConflictView::Body(values) => sides("Body", values, |value| Some(value.clone())),
        ConflictView::Parent(values) => sides("Parent", values, |value| {
            let (part, label) = value.line();
            Some(format!("{part}: {}", label.full()))
        }),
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

pub fn tasks(tasks: &[TaskListRow]) -> String {
    let rows = tasks
        .iter()
        .map(|task| {
            [
                task.key.clone(),
                task.kind.as_str().to_owned(),
                task.status.as_str().to_owned(),
                task.priority.as_str().to_owned(),
                if task.divergent {
                    format!("{} (divergent)", task.title.as_str())
                } else {
                    task.title.as_str().to_owned()
                },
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
    let provenance = change
        .envelope
        .provenance
        .as_ref()
        .map(|source| format!("Imported from {}: {}", source.commit(), source.path()));
    [heading]
        .into_iter()
        .chain(provenance)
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
        ConflictPart::Parent => "parent",
    };
    format!("Recorded a conflict: {} {part}", target.task.full())
}

fn heading(envelope: &Envelope) -> String {
    let mut heading = format!("{}  {}", envelope.time, envelope.source.as_str());
    if let Some(author) = &envelope.author {
        heading = format!("{heading}  {}", author.full());
    }
    heading
}

fn set(set: &Set) -> Vec<String> {
    match set {
        Set::Field { name, value } => member(name.as_str(), Some(&field_value(value))),
        Set::UnsetField(field) => member(field.as_str(), None),
        Set::Body(body) => member("body", Some(body.as_str()).filter(|body| !body.is_empty())),
        Set::Relation {
            relation,
            peer,
            present,
        } => {
            let verb = if *present { "Added" } else { "Removed" };
            vec![format!("{verb} {} {}", relation.as_str(), peer.full())]
        }
        Set::Project(project) => member("project", Some(&project.full())),
        Set::Parent(parent) => member("parent", Some(&parent.full())),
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
    page(
        format!("{}: {}", project.key.as_str(), project.name.as_str()),
        (
            "Description",
            project
                .description
                .as_ref()
                .map(|line| line.as_str().to_owned()),
        ),
        [
            (
                "When to read",
                project
                    .when_to_read
                    .as_ref()
                    .map(|line| line.as_str().to_owned()),
            ),
            (
                "Status",
                project.status.as_ref().map(|word| word.as_str().to_owned()),
            ),
            ("Created", Some(project.created_at.to_string())),
            ("Updated", Some(project.updated_at.to_string())),
        ],
        &project.body,
    )
}

pub fn projects(projects: &[ProjectListRow]) -> String {
    let rows = projects
        .iter()
        .map(|project| {
            let summary = [Some(&project.name), project.description.as_ref()]
                .into_iter()
                .flatten()
                .map(|line| line.as_str())
                .collect::<Vec<_>>()
                .join(" - ");
            [project.key.as_str().to_owned(), summary]
        })
        .collect();
    table(rows, "No projects found.")
}

/// A heading, the facts that have a value (labels line up across all of them), and the body after a blank line.
fn page<'a>(
    heading: String,
    first: (&'a str, Option<String>),
    rest: impl IntoIterator<Item = (&'a str, Option<String>)>,
    body: &str,
) -> String {
    let rest: Vec<_> = rest.into_iter().collect();
    let width = rest
        .iter()
        .fold(first.0.len(), |width, (label, _)| width.max(label.len()))
        + ": ".len();
    let mut lines = vec![heading];
    for (label, value) in std::iter::once(first).chain(rest) {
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
fn table<const COLUMNS: usize>(rows: Vec<[String; COLUMNS]>, empty: &str) -> String {
    if rows.is_empty() {
        return empty.to_owned();
    }
    let mut widths = [0; COLUMNS];
    for row in &rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.len());
        }
    }
    rows.iter()
        .map(|row| {
            row.iter()
                .zip(widths)
                .map(|(cell, width)| format!("{cell:<width$}"))
                .collect::<Vec<_>>()
                .join("  ")
                .trim_end()
                .to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn field_value(value: &FieldValue) -> String {
    match value {
        FieldValue::Identity(label) => label.full(),
        FieldValue::Value(value) => shown(value),
    }
}

fn shown(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => json::convert(other).to_string(),
    }
}
