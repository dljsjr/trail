use std::collections::BTreeMap;

use trail_commands::{FileContents, FilesByPath};
use trail_file_format::{ConflictBlock, ProjectFile};
use trail_id::EntityId;
use trail_keys::unique_prefixes;
use trail_views::{StoreView, project_file, task_file};

use crate::Error;

/// The contents to write for each task and project, by path relative to the
/// task directory.
pub(crate) fn format_contents(view: &StoreView) -> Result<FilesByPath, Error> {
    let mut files = BTreeMap::new();
    let mut by_key: BTreeMap<&str, BTreeMap<EntityId, ProjectFile>> = BTreeMap::new();
    for project in &view.projects {
        by_key
            .entry(project.key.as_str())
            .or_default()
            .insert(project.id, project_file(project));
    }
    for (key, projects) in by_key {
        for (id, name, file) in named_project_files(projects) {
            files.insert(
                format!("{key}/{name}"),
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

/// The file of each of the projects that share a key, with its name:
/// `PROJECT.md`, or `PROJECT-<prefix>.md` when there are several.
fn named_project_files(
    projects: BTreeMap<EntityId, ProjectFile>,
) -> Vec<(EntityId, String, ProjectFile)> {
    if projects.len() == 1 {
        return projects
            .into_iter()
            .map(|(id, file)| (id, "PROJECT.md".to_owned(), file))
            .collect();
    }
    unique_prefixes(projects)
        .map(|(id, prefix, file)| (id, format!("PROJECT-{prefix}.md"), file))
        .collect()
}
