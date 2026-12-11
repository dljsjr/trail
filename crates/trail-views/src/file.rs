use std::collections::BTreeMap;

use trail_jcs::Value;
use trail_schema::fields;
use trail_task_md::{
    BlockValues, FieldLine, Markdown, SpelledId, TaskFile, WrittenLocation, WrittenParent,
    WrittenValue,
};

use crate::{ConflictView, FieldValue, Label, ParentLabel, TaskSummary, TaskView};

pub fn task_markdown(task: &TaskView) -> Result<String, trail_task_md::Error> {
    Ok(task_document(task)?.1.text)
}

pub fn task_document(view: &TaskView) -> Result<(TaskFile, Markdown), trail_task_md::Error> {
    let file = task_file(&view.summary, view.legacy_keys.as_deref(), &view.conflicts);
    let notes: Vec<_> = view
        .rule_conflicts
        .iter()
        .map(ToString::to_string)
        .collect();
    let markdown = file.render(&notes)?;
    Ok((file, markdown))
}

pub(crate) fn task_file(
    task: &TaskSummary,
    legacy_keys: Option<&[String]>,
    conflicts: &[ConflictView],
) -> TaskFile {
    let mut fields: BTreeMap<_, _> = [
        (fields::TITLE, Some(text(task.title.as_str()))),
        (
            fields::STATUS,
            Some(WrittenValue::Status(task.status.clone())),
        ),
        (fields::PRIORITY, Some(text(task.priority.as_str()))),
        (
            fields::RESOLUTION,
            task.resolution.clone().map(WrittenValue::Resolution),
        ),
        (fields::ASSIGNEE, Some(identity(&task.assignee))),
        (fields::REPORTER, Some(identity(&task.reporter))),
        (
            fields::LEGACY_KEYS,
            legacy_keys.map(|keys| {
                WrittenValue::Json(Value::Array(
                    keys.iter().cloned().map(Value::String).collect(),
                ))
            }),
        ),
    ]
    .into_iter()
    .filter_map(|(name, value)| Some((name, FieldLine::Plain(value?))))
    .collect();
    let mut body_block = None;
    let mut location = WrittenLocation::Lines {
        project: task.project.as_ref().map(spelled),
        parent: task.parent.as_ref().map(spelled),
    };
    for conflict in conflicts {
        match conflict {
            ConflictView::Field { name, values } => {
                let show = |value: &Option<FieldValue>| {
                    value.as_ref().map(|value| match value {
                        FieldValue::Value(value) => WrittenValue::Json(value.clone()),
                        FieldValue::Identity(label) => identity(label),
                    })
                };
                fields.insert(
                    name.clone(),
                    FieldLine::Block(BlockValues {
                        base: show(&values.base),
                        sides: values.sides.map_ref(show),
                    }),
                );
            }
            ConflictView::Parent(values) => {
                let show = |value: &ParentLabel| match value {
                    ParentLabel::Project(label) => WrittenParent::Project(spelled(label)),
                    ParentLabel::Parent(label) => WrittenParent::Task(spelled(label)),
                };
                location = WrittenLocation::Block(BlockValues {
                    base: show(&values.base),
                    sides: values.sides.map_ref(show),
                });
            }
            ConflictView::Body(values) => {
                body_block = Some(BlockValues {
                    base: values.base.clone(),
                    sides: values.sides.clone(),
                });
            }
        }
    }
    TaskFile {
        kind: task.kind.clone(),
        location,
        fields,
        created_at: task.created_at,
        updated_at: task.updated_at,
        relations: task
            .relations
            .iter()
            .map(|(relation, peers)| (relation.clone(), peers.iter().map(spelled).collect()))
            .collect(),
        body: task.body.clone(),
        body_block,
        divergence: task.divergent.as_ref().map(ToString::to_string),
    }
}

fn text(value: &str) -> WrittenValue {
    WrittenValue::Json(Value::String(value.to_owned()))
}

fn identity(label: &Label) -> WrittenValue {
    WrittenValue::Identity(spelled(label))
}

fn spelled(label: &Label) -> SpelledId {
    SpelledId {
        id: label.id,
        spelling: label.full(),
    }
}
