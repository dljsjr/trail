use std::collections::BTreeMap;

use trail_commands::{FileContents, FilesByPath};
use trail_config::MinKeyLength;
use trail_file_format::{ConflictBlock, ProjectFile, TaskFile};
use trail_id::EntityId;
use trail_jcs::Value;
use trail_keys::unique_prefixes;
use trail_payload::{FieldName, RelationType};
use trail_schema::fields;
use trail_views::{ProjectView, StoreView, TaskView};

use crate::{Error, conflicts::conflict_block};

/// The contents to write for each task and project, by path relative to the
/// task directory.
pub(crate) fn format_contents(view: &StoreView) -> Result<FilesByPath, Error> {
    let mut files = BTreeMap::new();
    let mut by_key: BTreeMap<&str, Vec<(EntityId, ProjectFile)>> = BTreeMap::new();
    for project in &view.projects {
        by_key
            .entry(project.key.as_str())
            .or_default()
            .push((project.id, project_file(project)));
    }
    for (key, projects) in by_key {
        let file_names = project_file_names(&projects, view.min_key_length);
        for (id, file) in projects {
            files.insert(
                format!("{key}/{}", file_names[&id]),
                file_contents(id, file.write(), &file.conflicts)?,
            );
        }
    }
    for task in &view.tasks {
        let file = task_file(task);
        let path = format!("{}/{}.md", file.project, task.key);
        files.insert(path, file_contents(task.id, file.write(), &file.conflicts)?);
    }
    Ok(files)
}

fn file_contents(
    entity: EntityId,
    written: Result<String, trail_file_format::Error>,
    conflicts: &[ConflictBlock],
) -> Result<FileContents, Error> {
    let text = written.map_err(|source| Error::Format { entity, source })?;
    Ok(FileContents {
        entity,
        bytes: text.into_bytes(),
        body_in_conflict: conflicts
            .iter()
            .any(|block| matches!(block, ConflictBlock::Body { .. })),
    })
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
        (fields::LEGACY_KEY, task.legacy_key.as_deref().map(text)),
    ];
    let mut relations: BTreeMap<&RelationType, Vec<String>> = BTreeMap::new();
    for link in &task.relations {
        relations
            .entry(&link.relation)
            .or_default()
            .push(link.peer.full());
    }
    TaskFile {
        project: task.project.full(),
        kind: task.kind.as_str().to_owned(),
        parent: task.parent.as_ref().map(|parent| parent.full()),
        fields: present(fields),
        created_at: task.created_at,
        updated_at: task.updated_at,
        relations: relations
            .into_iter()
            .map(|(relation, peers)| (relation.clone(), peers))
            .collect(),
        body: task.body.clone(),
        conflicts: task.conflicts.iter().map(conflict_block).collect(),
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

/// `PROJECT.md`, or `PROJECT-<prefix>.md` when other projects share the key.
fn project_file_names(
    projects: &[(EntityId, ProjectFile)],
    minimum: MinKeyLength,
) -> BTreeMap<EntityId, String> {
    if let [(id, _)] = projects {
        return BTreeMap::from([(*id, "PROJECT.md".to_owned())]);
    }
    let ids: Vec<_> = projects.iter().map(|(id, _)| *id).collect();
    unique_prefixes(&ids, minimum)
        .into_iter()
        .map(|(id, prefix)| (id, format!("PROJECT-{prefix}.md")))
        .collect()
}

fn project_file(project: &ProjectView) -> ProjectFile {
    let fields = [
        (fields::KEY, Some(text(project.key.as_str()))),
        (fields::NAME, Some(text(project.name.as_str()))),
        (
            fields::DESCRIPTION,
            project.description.as_ref().map(|line| text(line.as_str())),
        ),
        (
            fields::WHEN_TO_READ,
            project
                .when_to_read
                .as_ref()
                .map(|line| text(line.as_str())),
        ),
        (
            fields::STATUS,
            project.status.as_ref().map(|word| text(word.as_str())),
        ),
    ];
    ProjectFile {
        fields: present(fields),
        created_at: project.created_at,
        updated_at: project.updated_at,
        body: project.body.clone(),
        conflicts: project.conflicts.iter().map(conflict_block).collect(),
    }
}
