use std::collections::BTreeMap;

use trail_backend_gix::{BLOB_MODE, Git, TREE_MODE};
use trail_object_id::ObjectId;
use trail_op::ImportPath;
use trail_schema::Schema;

use crate::{
    DataError, Error, LegacyKey, Project, ProjectMetadata, SourcePath, Task, project,
    task::{self, LegacyProjectKey},
};

#[derive(Debug, PartialEq, Eq)]
pub struct MovedKey {
    pub old: LegacyKey,
    pub target: LegacyKey,
    pub path: ImportPath,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Family {
    task: Task,
    children: Vec<Task>,
}

impl Family {
    pub fn task(&self) -> &Task {
        &self.task
    }

    pub fn children(&self) -> &[Task] {
        &self.children
    }

    pub fn tasks(&self) -> impl Iterator<Item = &Task> {
        std::iter::once(&self.task).chain(&self.children)
    }
}

pub(crate) struct Catalog {
    pub(crate) projects: Vec<Project>,
    pub(crate) moves: Vec<MovedKey>,
}

pub(crate) fn scan(git: &Git, tree: ObjectId, root: &SourcePath) -> Result<Catalog, Error> {
    let mut scanner = Scanner {
        git,
        moves: Vec::new(),
        order: 0,
        schema: Schema::format_1(),
    };
    let mut projects = Vec::new();
    for directory in git.tree(tree)? {
        let child = child_name(&directory.name).ok_or_else(|| Error::Layout(root.clone()))?;
        let name = child.as_str();
        let path = root.join(&child);
        if root_artifact(name, directory.mode) {
            continue;
        }
        if directory.mode != TREE_MODE {
            return Err(Error::Layout(SourcePath::item(path)));
        }
        let key = LegacyProjectKey::parse(name)
            .ok_or_else(|| Error::Layout(SourcePath::item(path.clone())))?;
        let mut project = PendingProject {
            key,
            path: path.clone(),
            metadata: None,
            tasks: Vec::new(),
        };
        scanner.folder(directory.id, &path, &mut project, None, false)?;
        projects.push(project);
    }
    link_catalog(projects, scanner.moves)
}

struct Scanner<'a> {
    git: &'a Git,
    moves: Vec<MovedKey>,
    order: usize,
    schema: Schema,
}

struct PendingProject {
    key: LegacyProjectKey,
    path: ImportPath,
    metadata: Option<ProjectMetadata>,
    tasks: Vec<PendingTask>,
}

struct PendingTask {
    task: Task,
    parent: Option<LegacyKey>,
}

impl Scanner<'_> {
    fn folder(
        &mut self,
        tree: ObjectId,
        directory: &ImportPath,
        project: &mut PendingProject,
        parent: Option<&LegacyKey>,
        archived: bool,
    ) -> Result<(), Error> {
        for entry in self.git.tree(tree)? {
            let child = child_name(&entry.name)
                .ok_or_else(|| Error::Layout(SourcePath::item(directory.clone())))?;
            let name = child.as_str();
            let file = directory.join(&child);
            match (entry.mode, name) {
                (TREE_MODE, "archive") if parent.is_none() && !archived => {
                    self.folder(entry.id, &file, project, None, true)?;
                }
                (TREE_MODE, _) if parent.is_none() => {
                    let parent = project_task_key(name, &project.key, &file)?;
                    self.folder(entry.id, &file, project, Some(&parent), archived)?;
                }
                (mode, "PROJECT.md") if regular(mode) && !archived && parent.is_none() => {
                    let metadata = project::parse(
                        &self.schema,
                        &self.git.blob(entry.id)?,
                        project.key.project_key(),
                    )
                    .map_err(|source| Error::Data {
                        path: file.clone(),
                        source,
                    })?;
                    project.path = file;
                    project.metadata = Some(metadata);
                }
                (mode, other) if regular(mode) => {
                    if let Some(base) = other.strip_suffix(".moved")
                        && !archived
                        && parent.is_none()
                    {
                        let old = project_task_key(base, &project.key, &file)?;
                        let bytes = self.git.blob(entry.id)?;
                        let target = moved_target(&bytes).map_err(|source| Error::Data {
                            path: file.clone(),
                            source,
                        })?;
                        self.moves.push(MovedKey {
                            old,
                            target,
                            path: file,
                        });
                    } else if let Some(base) = other.strip_suffix(".md") {
                        let key = project_task_key(base, &project.key, &file)?;
                        let bytes = self.git.blob(entry.id)?;
                        let task = task::parse(
                            &self.schema,
                            &bytes,
                            file.clone(),
                            key,
                            parent,
                            archived,
                            self.order,
                        )
                        .map_err(|source| Error::Data { path: file, source })?;
                        self.order += 1;
                        project.tasks.push(PendingTask {
                            task,
                            parent: parent.cloned(),
                        });
                    } else {
                        return Err(Error::Layout(SourcePath::item(file)));
                    }
                }
                _ => return Err(Error::Layout(SourcePath::item(file))),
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

fn link_catalog(projects: Vec<PendingProject>, moves: Vec<MovedKey>) -> Result<Catalog, Error> {
    let mut paths = BTreeMap::new();
    for row in projects.iter().flat_map(|project| &project.tasks) {
        remember_path(&mut paths, &row.task.key, &row.task.path)?;
    }
    // Duplicate task keys take precedence over bad parents, and bad parents over moves.
    let projects = projects
        .into_iter()
        .map(PendingProject::link)
        .collect::<Result<_, _>>()?;
    for moved in &moves {
        remember_path(&mut paths, &moved.old, &moved.path)?;
    }
    Ok(Catalog { projects, moves })
}

fn remember_path(
    paths: &mut BTreeMap<LegacyKey, ImportPath>,
    key: &LegacyKey,
    path: &ImportPath,
) -> Result<(), Error> {
    if let Some(first) = paths.insert(key.clone(), path.clone()) {
        return Err(Error::Duplicate {
            first,
            second: path.clone(),
        });
    }
    Ok(())
}

impl PendingProject {
    fn link(self) -> Result<Project, Error> {
        let mut families = Vec::new();
        let mut pending_children = Vec::new();
        for PendingTask { task, parent } in self.tasks {
            match parent {
                None => families.push(Family {
                    task,
                    children: Vec::new(),
                }),
                Some(parent) => pending_children.push((parent, task)),
            }
        }
        let mut roots: BTreeMap<_, _> = families
            .iter_mut()
            .map(|family| {
                (
                    &family.task.key,
                    (family.task.archived, &mut family.children),
                )
            })
            .collect();
        for (parent, task) in pending_children {
            let Some((_, children)) = roots
                .get_mut(&parent)
                .filter(|(archived, _)| *archived == task.archived)
            else {
                return Err(Error::Data {
                    path: task.path,
                    source: DataError::Placement,
                });
            };
            children.push(task);
        }
        Ok(Project {
            key: self.key.into_key(),
            path: self.path,
            metadata: self.metadata,
            families,
        })
    }
}

fn child_name(bytes: &[u8]) -> Option<ImportPath> {
    std::str::from_utf8(bytes)
        .ok()
        .and_then(|name| ImportPath::component(name).ok())
}

fn project_task_key(
    name: &str,
    project: &LegacyProjectKey,
    path: &ImportPath,
) -> Result<LegacyKey, Error> {
    let digits = name
        .strip_prefix(project.project_key().as_str())
        .and_then(|tail| tail.strip_prefix('-'))
        .ok_or_else(|| Error::Layout(SourcePath::item(path.clone())))?;
    project.task_key(digits).map_err(|source| Error::Data {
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
