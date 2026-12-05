use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use trail_id::EntityId;
use trail_jcs::Value;
use trail_legacy::{Project, Snapshot, SourcePath, Task};
use trail_object_id::ObjectId;
use trail_op::{EntityType, ImportProvenance, Timestamp};
use trail_payload::{Create, Placement};
use trail_schema::{Schema, UNASSIGNED, fields};
use trail_store::{NewOrigin, Staging};
use trail_views::{State, StoreView};

use crate::{
    BoxError, Error, IdentityConfig, Session, TaskFilesError, now,
    write::{Author, Change},
};

pub trait ImportTaskFiles {
    fn import_obstacle(&self) -> Result<Option<PathBuf>, TaskFilesError>;
    fn write_import(&self, view: &StoreView) -> Result<(), TaskFilesError>;
}

#[derive(Clone, Copy)]
pub enum ImportMode {
    Preview,
    Publish,
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("This destination already has Trail data")]
    Nonempty,
    #[error("Can't import because this destination path is occupied: {0}")]
    Occupied(PathBuf),
    #[error("No legacy projects were found in the selected task directory: {0}")]
    Empty(SourcePath),
    #[error("Can't import {kind} yet: {path}")]
    Unsupported {
        kind: &'static str,
        path: SourcePath,
    },
    #[error("The creation time is outside the range Trail supports: {0}")]
    Timestamp(SourcePath),
    #[error("Couldn't map the legacy task to a project and identities: {0}")]
    Mapping(SourcePath),
    #[error("Saved the import, but couldn't write its task files")]
    FilesAfterPublish(#[source] TaskFilesError),
    #[error("Saved the import, but couldn't save its local identity")]
    IdentityAfterPublish(#[source] BoxError),
}

#[derive(Debug)]
pub struct ImportReport {
    pub commit: ObjectId,
    pub path: String,
    pub projects: usize,
    pub tasks: usize,
    pub identities: usize,
}

impl<C: IdentityConfig, R: ImportTaskFiles> Session<C, R> {
    pub fn import_legacy(
        &mut self,
        source: &Snapshot,
        mode: ImportMode,
    ) -> Result<ImportReport, Error> {
        let time = now()?;
        match mode {
            ImportMode::Preview => {
                let mut staging = self.store.staging()?;
                let (_, report) = self.plan_legacy_import(source, &mut staging, time)?;
                staging.check()?;
                Ok(report)
            }
            ImportMode::Publish => {
                let lock = self
                    .store
                    .lock(|message| self.diagnostics.progress(message))?;
                let mut txn = lock.txn()?;
                let (author, report) = self.plan_legacy_import(source, txn.staging(), time)?;
                let receipt = author
                    .commit(
                        txn,
                        &self.clone_config,
                        self.observer.as_mut(),
                        time,
                        "Import legacy tasks",
                    )
                    .map_err(|error| match error {
                        Error::SaveIdentity(source) => {
                            ImportError::IdentityAfterPublish(source).into()
                        }
                        error => error,
                    })?;
                let view =
                    State::read_at(&self.store, &self.schema, receipt.new)?.view(&self.schema)?;
                self.task_files
                    .write_import(&view)
                    .map_err(ImportError::FilesAfterPublish)?;
                Ok(report)
            }
        }
    }

    fn plan_legacy_import(
        &self,
        source: &Snapshot,
        staging: &mut Staging<'_>,
        now: Timestamp,
    ) -> Result<(Author, ImportReport), Error> {
        let state = State::read_snapshot(staging.snapshot(), &self.schema)?;
        if !state.is_empty() {
            return Err(ImportError::Nonempty.into());
        }
        if let Some(path) = self
            .task_files
            .import_obstacle()
            .map_err(Error::CheckTaskFiles)?
        {
            return Err(ImportError::Occupied(path).into());
        }
        if source.projects.is_empty() {
            return Err(ImportError::Empty(source.root.clone()).into());
        }
        if let Some(moved) = source.moves.first() {
            return Err(ImportError::Unsupported {
                kind: "moved task keys",
                path: moved.path.clone(),
            }
            .into());
        }
        for task in &source.tasks {
            if task.archived {
                return Err(ImportError::Unsupported {
                    kind: "archived tasks",
                    path: task.path.clone(),
                }
                .into());
            }
            if task.parent.is_some()
                || !task.blocked_by.is_empty()
                || !task.depends_on.is_empty()
                || !task.related.is_empty()
            {
                return Err(ImportError::Unsupported {
                    kind: "task links",
                    path: task.path.clone(),
                }
                .into());
            }
        }

        let schema = &self.schema;
        let author = Author::load(&self.clone_config, schema, &state, staging, now)?;
        let people = import_people(staging, schema, source, &author, now)?;
        let mut projects = BTreeMap::new();
        for project in &source.projects {
            let (create, time) = project_payload(project, source)?;
            let id = stage_create(
                staging,
                schema,
                EntityType::Project,
                create,
                import_origin(source.commit, &project.path, author.id)?,
                time,
            )?;
            projects.insert(project.key.as_str(), id);
        }
        for task in &source.tasks {
            let mapping = || ImportError::Mapping(task.path.clone());
            let project = *projects.get(task.project.as_str()).ok_or_else(mapping)?;
            let reporter = *people.get(task.reporter.as_str()).ok_or_else(mapping)?;
            let assignee = match &task.assignee {
                None => UNASSIGNED,
                Some(person) => *people.get(person.as_str()).ok_or_else(mapping)?,
            };
            let time = stored_time(task.created_at.as_millisecond(), &task.path)?;
            stage_create(
                staging,
                schema,
                EntityType::Task,
                task_payload(task, project, reporter, assignee),
                import_origin(source.commit, &task.path, author.id)?,
                time,
            )?;
        }
        Ok((
            author,
            ImportReport {
                commit: source.commit,
                path: source.root.as_str().to_owned(),
                projects: projects.len(),
                tasks: source.tasks.len(),
                identities: people.len(),
            },
        ))
    }
}

fn import_people<'a>(
    staging: &mut Staging<'_>,
    schema: &Schema,
    source: &'a Snapshot,
    author: &Author,
    time: Timestamp,
) -> Result<BTreeMap<&'a str, EntityId>, Error> {
    let names: BTreeSet<_> = source
        .tasks
        .iter()
        .flat_map(|task| {
            std::iter::once(task.reporter.as_str())
                .chain(task.assignee.iter().map(|name| name.as_str()))
        })
        .collect();
    names
        .into_iter()
        .map(|name| {
            let create = Create {
                fields: [
                    (fields::NAME, text(name)),
                    (fields::ALIASES, Value::Array(vec![text(name)])),
                ]
                .into(),
                body: String::new(),
                placement: None,
            };
            let id = stage_create(
                staging,
                schema,
                EntityType::Identity,
                create,
                NewOrigin::Command(author.id),
                time,
            )?;
            Ok((name, id))
        })
        .collect()
}

fn project_payload(project: &Project, source: &Snapshot) -> Result<(Create, Timestamp), Error> {
    let key = project.key.as_str();
    let data = project.metadata.as_ref();
    let fields = [
        (fields::KEY, Some(key)),
        (
            fields::NAME,
            Some(data.map_or(key, |data| data.name.as_str())),
        ),
        (
            fields::DESCRIPTION,
            data.map(|data| data.description.as_str()),
        ),
        (
            fields::WHEN_TO_READ,
            data.map(|data| data.when_to_read.as_str()),
        ),
        (fields::STATUS, data.map(|data| data.status.as_str())),
    ]
    .into_iter()
    .filter_map(|(key, value)| value.map(|value| (key, text(value))))
    .collect();
    let create = Create {
        fields,
        body: data.map_or_else(String::new, |data| data.body.as_str().to_owned()),
        placement: None,
    };
    let timestamp = data.map_or(source.commit_time, |data| data.created_at);
    Ok((
        create,
        stored_time(timestamp.as_millisecond(), &project.path)?,
    ))
}

fn task_payload(task: &Task, project: EntityId, reporter: EntityId, assignee: EntityId) -> Create {
    let mut fields = BTreeMap::from([
        (fields::TITLE, text(task.title.as_str())),
        (fields::STATUS, text(task.status.as_str())),
        (fields::PRIORITY, text(task.priority.as_str())),
        (fields::REPORTER, text(reporter.to_string())),
        (fields::ASSIGNEE, text(assignee.to_string())),
        (
            fields::LEGACY_KEYS,
            Value::Array(vec![text(task.key.as_str())]),
        ),
    ]);
    if let Some(resolution) = &task.resolution {
        fields.insert(fields::RESOLUTION, text(resolution.as_str()));
    }
    Create {
        fields,
        body: task.body.as_str().to_owned(),
        placement: Some(Placement {
            kind: task.kind.as_str().to_owned(),
            parent: None,
            project,
        }),
    }
}

fn stage_create(
    staging: &mut Staging<'_>,
    schema: &Schema,
    ty: EntityType,
    create: Create,
    origin: NewOrigin,
    time: Timestamp,
) -> Result<EntityId, Error> {
    Ok(Change::Create(create, Vec::new())
        .stage(staging, schema, ty, origin, time)?
        .entity())
}

fn import_origin(
    commit: ObjectId,
    path: &SourcePath,
    author: EntityId,
) -> Result<NewOrigin, Error> {
    Ok(NewOrigin::Import {
        author,
        provenance: ImportProvenance::new(commit, path.as_str())?,
    })
}

fn stored_time(millis: i64, path: &SourcePath) -> Result<Timestamp, Error> {
    u64::try_from(millis)
        .ok()
        .and_then(|value| value.try_into().ok())
        .ok_or_else(|| ImportError::Timestamp(path.clone()).into())
}

fn text(value: impl Into<String>) -> Value {
    Value::String(value.into())
}
