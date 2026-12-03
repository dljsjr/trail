use std::collections::BTreeMap;

use trail_commands::{FileContents, FilesByPath, ProjectView, StoreView, TaskView};
use trail_config::MinKeyLength;
use trail_file_format::{ConflictBlock, ProjectFile, TaskFile};
use trail_id::EntityId;
use trail_jcs::Value;
use trail_keys::{ProjectKey, unique_prefixes};
use trail_payload::{FieldName, RelationType};

use crate::{Error, conflicts::conflict_block};

/// The contents to write for each task and project, by path relative to the
/// task directory. An entity that holds operations this version does not
/// understand, a task without a placement or times, and a project without a
/// key or times have no file.
pub(crate) fn format_contents(view: &StoreView) -> Result<FilesByPath, Error> {
    let mut files = BTreeMap::new();
    let mut by_key: BTreeMap<&str, Vec<(EntityId, ProjectFile)>> = BTreeMap::new();
    for project in &view.projects {
        if let Some((key, file)) = project_file(project) {
            by_key
                .entry(key.as_str())
                .or_default()
                .push((project.id, file));
        }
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
        if let Some((directory, file)) = task_file(task) {
            let path = format!("{directory}/{}.md", task.key);
            files.insert(path, file_contents(task.id, file.write(), &file.conflicts)?);
        }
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

fn task_file(task: &TaskView) -> Option<(String, TaskFile)> {
    if task.holds_newer_data {
        return None;
    }
    let project = task.project.as_ref()?;
    let mut fields = task.fields.clone();
    let title = fields.remove(&field_name("title")).unwrap_or(Value::Null);
    for (name, label) in [("assignee", &task.assignee), ("reporter", &task.reporter)] {
        if let Some(label) = label {
            fields.insert(field_name(name), Value::String(label.full()));
        }
    }
    let mut relations: BTreeMap<&RelationType, Vec<String>> = BTreeMap::new();
    for link in &task.relations {
        relations
            .entry(&link.relation)
            .or_default()
            .push(link.peer.full());
    }
    let file = TaskFile {
        title,
        project: project.full(),
        kind: task.kind.clone()?,
        parent: task.parent.as_ref().map(|parent| parent.full()),
        fields: fields.into_iter().collect(),
        created_at_ms: task.created_at?,
        updated_at_ms: task.updated_at?,
        relations: relations
            .into_iter()
            .map(|(relation, peers)| (relation.clone(), peers))
            .collect(),
        body: task.body.clone(),
        conflicts: task.conflicts.iter().map(conflict_block).collect(),
    };
    Some((project.full(), file))
}

fn field_name(name: &str) -> FieldName {
    name.parse().expect("a fixed field name is valid")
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

fn project_file(project: &ProjectView) -> Option<(&ProjectKey, ProjectFile)> {
    if project.holds_newer_data {
        return None;
    }
    let file = ProjectFile {
        fields: project.fields.clone().into_iter().collect(),
        created_at_ms: project.created_at?,
        updated_at_ms: project.updated_at?,
        body: project.body.clone(),
        conflicts: project.conflicts.iter().map(conflict_block).collect(),
    };
    Some((project.key.as_ref()?, file))
}
