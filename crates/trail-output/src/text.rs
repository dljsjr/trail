use trail_board::{Label, ProjectView, TaskView};
use trail_jcs::Value;

use crate::{field, json};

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
