use trail_jcs::Value;
use trail_payload::FieldName;
use trail_schema::fields;
use trail_task_md::{ConflictBlock, Markdown, TaskFile};

use crate::{ConflictView, FieldValue, Label, TaskView};

pub fn task_markdown(task: &TaskView) -> Result<String, trail_task_md::Error> {
    task_file(task).write()
}

pub fn render_task(task: &TaskView) -> Result<Markdown, trail_task_md::Error> {
    task_file(task).render()
}

fn task_file(task: &TaskView) -> TaskFile {
    let fields = [
        (fields::TITLE, Some(text(task.title.as_str()))),
        (fields::STATUS, Some(text(task.status.as_str()))),
        (fields::PRIORITY, Some(text(task.priority.as_str()))),
        (
            fields::RESOLUTION,
            task.resolution.as_ref().map(|word| text(word.as_str())),
        ),
        (fields::ASSIGNEE, Some(Value::String(task.assignee.full()))),
        (fields::REPORTER, Some(Value::String(task.reporter.full()))),
        (
            fields::LEGACY_KEYS,
            task.legacy_keys
                .clone()
                .map(|keys| Value::Array(keys.into_iter().map(Value::String).collect())),
        ),
    ];
    TaskFile {
        project: task.project.full(),
        kind: task.kind.as_str().to_owned(),
        parent: task.parent.as_ref().map(|parent| parent.full()),
        fields: present(fields),
        created_at: task.created_at,
        updated_at: task.updated_at,
        relations: task
            .relations
            .iter()
            .map(|(relation, peers)| (relation.clone(), peers.iter().map(Label::full).collect()))
            .collect(),
        body: task.body.clone(),
        conflicts: task.conflicts.iter().map(conflict_block).collect(),
        rule_notes: task
            .rule_conflicts
            .iter()
            .map(ToString::to_string)
            .collect(),
    }
}

fn text(value: &str) -> Value {
    Value::String(value.to_owned())
}

/// The fields that have a value.
fn present<const N: usize>(fields: [(FieldName, Option<Value>); N]) -> Vec<(FieldName, Value)> {
    fields
        .into_iter()
        .filter_map(|(name, value)| Some((name, value?)))
        .collect()
}

fn conflict_block(conflict: &ConflictView) -> ConflictBlock {
    match conflict {
        ConflictView::Field { name, values } => {
            let show = |value: &Option<FieldValue>| {
                value.as_ref().map(|value| match value {
                    FieldValue::Value(value) => value.clone(),
                    FieldValue::Identity(label) => Value::String(label.full()),
                })
            };
            ConflictBlock::Field {
                name: name.clone(),
                base: show(&values.base),
                sides: values.sides.iter().map(show).collect(),
            }
        }
        ConflictView::Body(values) => ConflictBlock::Body {
            base: values.base.clone(),
            sides: values.sides.clone(),
        },
    }
}
