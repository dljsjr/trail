use std::collections::BTreeMap;

use trail_backend_gix::{BLOB_MODE, Git, TREE_MODE};
use trail_keys::ProjectKey;
use trail_object_id::ObjectId;
use trail_schema::Schema;

use crate::{DataError, Error, LegacyKey, Project, SourcePath, Task, project, task};

#[derive(Debug, PartialEq, Eq)]
pub struct MovedKey {
    pub old: LegacyKey,
    pub target: LegacyKey,
    pub path: SourcePath,
}

#[derive(Default)]
pub(crate) struct Catalog {
    pub(crate) projects: Vec<Project>,
    pub(crate) tasks: Vec<Task>,
    pub(crate) moves: Vec<MovedKey>,
}

pub(crate) fn scan(git: &Git, tree: ObjectId, root: &SourcePath) -> Result<Catalog, Error> {
    let mut scanner = Scanner {
        git,
        catalog: Catalog::default(),
        schema: Schema::format_1(),
    };
    for directory in git.tree(tree)? {
        let name = child_name(root, &directory.name)?;
        let path = root.join(name);
        if root_artifact(name, directory.mode) {
            continue;
        }
        if directory.mode != TREE_MODE || !task::project_spelling(name) {
            return Err(Error::Layout(path));
        }
        let key = name.parse().map_err(|_| Error::Layout(path.clone()))?;
        let mut project = Project {
            key,
            path: path.clone(),
            metadata: None,
        };
        scanner.folder(directory.id, &path, &mut project, None, false)?;
        scanner.catalog.projects.push(project);
    }
    check_keys(&scanner.catalog)?;
    Ok(scanner.catalog)
}

struct Scanner<'a> {
    git: &'a Git,
    catalog: Catalog,
    schema: Schema,
}

impl Scanner<'_> {
    fn folder(
        &mut self,
        tree: ObjectId,
        directory: &SourcePath,
        project: &mut Project,
        parent: Option<&LegacyKey>,
        archived: bool,
    ) -> Result<(), Error> {
        for entry in self.git.tree(tree)? {
            let name = child_name(directory, &entry.name)?;
            let file = directory.join(name);
            match (entry.mode, name) {
                (TREE_MODE, "archive") if parent.is_none() && !archived => {
                    self.folder(entry.id, &file, project, None, true)?;
                }
                (TREE_MODE, _) if parent.is_none() => {
                    let parent = project_task_key(name, &project.key, &file)?;
                    self.folder(entry.id, &file, project, Some(&parent), archived)?;
                }
                (mode, "PROJECT.md") if regular(mode) && !archived && parent.is_none() => {
                    let metadata =
                        project::parse(&self.schema, &self.git.blob(entry.id)?, &project.key)
                            .map_err(|source| Error::Data {
                                path: file.clone(),
                                source,
                            })?;
                    project.path = file;
                    project.metadata = Some(metadata);
                }
                (mode, other)
                    if regular(mode)
                        && other.ends_with(".moved")
                        && !archived
                        && parent.is_none() =>
                {
                    let base = other
                        .strip_suffix(".moved")
                        .ok_or_else(|| Error::Layout(file.clone()))?;
                    let old = project_task_key(base, &project.key, &file)?;
                    let bytes = self.git.blob(entry.id)?;
                    let target = moved_target(&bytes).map_err(|source| Error::Data {
                        path: file.clone(),
                        source,
                    })?;
                    self.catalog.moves.push(MovedKey {
                        old,
                        target,
                        path: file,
                    });
                }
                (mode, other) if regular(mode) && other.ends_with(".md") => {
                    let base = other
                        .strip_suffix(".md")
                        .ok_or_else(|| Error::Layout(file.clone()))?;
                    let key = project_task_key(base, &project.key, &file)?;
                    let bytes = self.git.blob(entry.id)?;
                    let task = task::parse(
                        &self.schema,
                        &bytes,
                        file.clone(),
                        key,
                        project.key.clone(),
                        parent.cloned(),
                        archived,
                    )
                    .map_err(|source| Error::Data { path: file, source })?;
                    self.catalog.tasks.push(task);
                }
                _ => return Err(Error::Layout(file)),
            }
        }
        Ok(())
    }
}

fn moved_target(bytes: &[u8]) -> Result<LegacyKey, DataError> {
    let text = std::str::from_utf8(bytes)?;
    let text = text
        .strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .unwrap_or(text);
    LegacyKey::parse(text)
}

fn check_keys(catalog: &Catalog) -> Result<(), Error> {
    let mut by_key = BTreeMap::new();
    for task in &catalog.tasks {
        if let Some(first) = by_key.insert(&task.key, task) {
            return Err(Error::Duplicate {
                first: first.path.clone(),
                second: task.path.clone(),
            });
        }
    }
    for task in &catalog.tasks {
        if let Some(parent) = &task.parent
            && !by_key
                .get(parent)
                .is_some_and(|owner| owner.parent.is_none() && owner.archived == task.archived)
        {
            return Err(Error::Data {
                path: task.path.clone(),
                source: DataError::Placement,
            });
        }
    }
    let mut paths: BTreeMap<_, _> = by_key
        .into_iter()
        .map(|(key, task)| (key, &task.path))
        .collect();
    for moved in &catalog.moves {
        if let Some(first) = paths.insert(&moved.old, &moved.path) {
            return Err(Error::Duplicate {
                first: first.clone(),
                second: moved.path.clone(),
            });
        }
    }
    Ok(())
}

fn child_name<'a>(parent: &SourcePath, bytes: &'a [u8]) -> Result<&'a str, Error> {
    std::str::from_utf8(bytes)
        .ok()
        .filter(|name| {
            !matches!(*name, "" | "." | "..")
                && !name.contains('/')
                && !name.chars().any(char::is_control)
        })
        .ok_or_else(|| Error::Layout(parent.clone()))
}

fn project_task_key(
    name: &str,
    project: &ProjectKey,
    path: &SourcePath,
) -> Result<LegacyKey, Error> {
    if !name
        .strip_prefix(project.as_str())
        .is_some_and(|tail| tail.starts_with('-'))
    {
        return Err(Error::Layout(path.clone()));
    }
    LegacyKey::parse(name).map_err(|source| Error::Data {
        path: path.clone(),
        source,
    })
}

pub(crate) fn regular(mode: u16) -> bool {
    matches!(mode, BLOB_MODE | 0o100755)
}

fn root_artifact(name: &str, mode: u16) -> bool {
    match name {
        "history" | ".tmp" => mode == TREE_MODE,
        ".gitignore" | "index.toon" | ".trail.lock" | ".DS_Store" => regular(mode),
        _ => false,
    }
}
