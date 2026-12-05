mod aliases;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use trail_id::EntityId;
use trail_jcs::Value;
use trail_legacy::{Project, Snapshot, SourcePath, Task};
use trail_log::Log;
use trail_object_id::ObjectId;
use trail_op::{EntityType, ImportProvenance, Timestamp};
use trail_payload::{Assignment, Create, Placement, Relation, RelationType};
use trail_schema::{Schema, UNASSIGNED, fields};
use trail_store::{NewOrigin, Staging};
use trail_views::{State, StoreView};

use crate::{
    Error, IdentityConfig, Session, TaskFilesError, now,
    write::{Author, Change, Previous},
};
use aliases::Aliases;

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
    #[error("Legacy move `{origin}` ends at missing task `{target}`: {path}")]
    MissingMoveTarget {
        origin: String,
        target: String,
        path: SourcePath,
    },
    #[error("Legacy move `{origin}` reaches a cycle at `{at}`: {path}")]
    MoveCycle {
        origin: String,
        at: String,
        path: SourcePath,
    },
    #[error("The creation time is outside the range Trail supports: {0}")]
    Timestamp(SourcePath),
    #[error("Couldn't map the project, parent, or identities of this legacy task: {0}")]
    Mapping(SourcePath),
    #[error("Legacy task `{task}` names missing task `{peer}` in `{relation}`")]
    MissingPeer {
        task: String,
        relation: RelationType,
        peer: String,
    },
    #[error("Saved the import, but couldn't write its task files")]
    FilesAfterPublish(#[source] TaskFilesError),
}

#[derive(Debug)]
pub struct ImportReport {
    pub commit: ObjectId,
    pub path: String,
    pub projects: usize,
    pub tasks: usize,
    pub archived_tasks: usize,
    pub moved_keys: usize,
    pub identities: usize,
    pub parent_links: usize,
    pub relations: ImportRelations,
}

#[derive(Debug, Default)]
pub struct ImportRelations {
    pub blocked_by: usize,
    pub depends_on: usize,
    pub related: usize,
}

impl<C: IdentityConfig, R: ImportTaskFiles> Session<C, R> {
    pub fn import_legacy(
        &mut self,
        source: &Snapshot,
        mode: ImportMode,
    ) -> Result<ImportReport, Error> {
        if source.projects().is_empty() {
            return Err(ImportError::Empty(source.root().clone()).into());
        }
        let aliases = Aliases::resolve(source)?;
        let mut staging = self.store.staging()?;
        let state = State::read_snapshot(staging.snapshot(), &self.schema)?;
        self.check_destination(&state)?;
        let time = now()?;
        match mode {
            ImportMode::Preview => {
                self.plan_legacy_import(source, &aliases, &state, &mut staging, time)?;
                staging.check()?;
            }
            ImportMode::Publish => {
                let lock = self
                    .store
                    .lock(|message| self.diagnostics.progress(message))?;
                let mut txn = lock.txn()?;
                let state = State::read_snapshot(txn.staging().snapshot(), &self.schema)?;
                self.check_destination(&state)?;
                let author =
                    self.plan_legacy_import(source, &aliases, &state, txn.staging(), time)?;
                let receipt = author.commit(
                    txn,
                    &self.clone_config,
                    self.observer.as_mut(),
                    time,
                    "Import legacy tasks",
                )?;
                let view =
                    State::read_at(&self.store, &self.schema, receipt.new)?.view(&self.schema)?;
                self.task_files
                    .write_import(&view)
                    .map_err(ImportError::FilesAfterPublish)?;
            }
        }
        Ok(import_report(source))
    }

    fn check_destination(&self, state: &State) -> Result<(), Error> {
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
        Ok(())
    }

    fn plan_legacy_import(
        &self,
        source: &Snapshot,
        aliases: &Aliases<'_>,
        state: &State,
        staging: &mut Staging<'_>,
        time: Timestamp,
    ) -> Result<Author, Error> {
        let schema = &self.schema;
        let author = Author::load(&self.clone_config, schema, state, staging, time)?;
        let people = import_people(staging, schema, source, &author, time)?;
        let mut projects = BTreeMap::new();
        for project in source.projects() {
            let (create, time) = project_payload(project, source)?;
            let id = stage_create(
                staging,
                schema,
                EntityType::Project,
                create,
                import_origin(source.commit(), &project.path, author.id)?,
                time,
            )?;
            projects.insert(project.key.as_str(), id.entity());
        }
        stage_tasks(
            staging, schema, source, aliases, &projects, &people, author.id,
        )?;
        Ok(author)
    }
}

fn import_report(source: &Snapshot) -> ImportReport {
    let mut relations = ImportRelations::default();
    let mut parent_links = 0;
    for task in source.tasks() {
        parent_links += usize::from(task.parent.is_some());
        relations.blocked_by += task.blocked_by.len();
        relations.depends_on += task.depends_on.len();
        relations.related += task.related.len();
    }
    ImportReport {
        commit: source.commit(),
        path: source.root().as_str().to_owned(),
        projects: source.projects().len(),
        tasks: source.tasks().len(),
        archived_tasks: source.tasks().iter().filter(|task| task.archived).count(),
        moved_keys: source.moves().len(),
        identities: legacy_people(source).len(),
        parent_links,
        relations,
    }
}

type StagedTasks<'source> = BTreeMap<&'source str, (Log, Timestamp)>;

fn stage_tasks(
    staging: &mut Staging<'_>,
    schema: &Schema,
    source: &Snapshot,
    aliases: &Aliases<'_>,
    projects: &BTreeMap<&str, EntityId>,
    people: &BTreeMap<&str, EntityId>,
    author: EntityId,
) -> Result<(), Error> {
    let mut tasks = StagedTasks::new();
    for child in [false, true] {
        for task in source
            .tasks()
            .iter()
            .filter(|task| task.parent.is_some() == child)
        {
            let mapping = || ImportError::Mapping(task.path.clone());
            let project = *projects.get(task.project.as_str()).ok_or_else(mapping)?;
            let reporter = *people.get(task.reporter.as_str()).ok_or_else(mapping)?;
            let assignee = match &task.assignee {
                None => UNASSIGNED,
                Some(person) => *people.get(person.as_str()).ok_or_else(mapping)?,
            };
            let parent = match &task.parent {
                None => None,
                Some(key) => Some(tasks.get(key.as_str()).ok_or_else(mapping)?.0.entity()),
            };
            let time = stored_time(task.created_at.as_millisecond(), &task.path)?;
            let log = stage_create(
                staging,
                schema,
                EntityType::Task,
                task_payload(task, project, parent, reporter, assignee, aliases),
                import_origin(source.commit(), &task.path, author)?,
                time,
            )?;
            tasks.insert(task.key.as_str(), (log, time));
        }
    }
    for task in source.tasks() {
        let assignments = relations(task, schema, &tasks, aliases)?;
        if !assignments.is_empty() {
            let (log, time) = tasks
                .get(task.key.as_str())
                .ok_or_else(|| ImportError::Mapping(task.path.clone()))?;
            let before = Previous {
                log,
                conflicts: &[],
            };
            Change::Edit(before, assignments).stage(
                staging,
                schema,
                EntityType::Task,
                NewOrigin::Command(author),
                *time,
            )?;
        }
    }
    Ok(())
}

fn relations(
    task: &Task,
    schema: &Schema,
    tasks: &StagedTasks<'_>,
    aliases: &Aliases<'_>,
) -> Result<Vec<Assignment>, Error> {
    let mut assignments = Vec::new();
    for (relation, peers) in [
        (schema.blocker_relation(), &task.blocked_by),
        (schema.dependency_relation(), &task.depends_on),
        (schema.related_relation(), &task.related),
    ] {
        let mut seen = BTreeSet::new();
        for peer in peers {
            let (target, _) = tasks.get(aliases.target(peer).as_str()).ok_or_else(|| {
                ImportError::MissingPeer {
                    task: task.key.as_str().to_owned(),
                    relation: relation.clone(),
                    peer: peer.as_str().to_owned(),
                }
            })?;
            let id = target.entity();
            if !seen.insert(id) {
                return Err(Error::RepeatedRelationPeer {
                    relation: relation.clone(),
                    key: peer.as_str().to_owned(),
                });
            }
            assignments.push(Assignment::Relation {
                relation: Relation {
                    relation: relation.clone(),
                    peer: id,
                },
                present: true,
            });
        }
    }
    Ok(assignments)
}

fn import_people<'a>(
    staging: &mut Staging<'_>,
    schema: &Schema,
    source: &'a Snapshot,
    author: &Author,
    time: Timestamp,
) -> Result<BTreeMap<&'a str, EntityId>, Error> {
    legacy_people(source)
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
            Ok((name, id.entity()))
        })
        .collect()
}

fn legacy_people(source: &Snapshot) -> BTreeSet<&str> {
    source
        .tasks()
        .iter()
        .flat_map(|task| {
            std::iter::once(task.reporter.as_str())
                .chain(task.assignee.iter().map(|name| name.as_str()))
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
    let timestamp = data.map_or(source.commit_time(), |data| data.created_at);
    Ok((
        create,
        stored_time(timestamp.as_millisecond(), &project.path)?,
    ))
}

fn task_payload(
    task: &Task,
    project: EntityId,
    parent: Option<EntityId>,
    reporter: EntityId,
    assignee: EntityId,
    aliases: &Aliases<'_>,
) -> Create {
    let mut fields = BTreeMap::from([
        (fields::TITLE, text(task.title.as_str())),
        (fields::STATUS, text(task.status.as_str())),
        (fields::PRIORITY, text(task.priority.as_str())),
        (fields::REPORTER, text(reporter.to_string())),
        (fields::ASSIGNEE, text(assignee.to_string())),
        (
            fields::LEGACY_KEYS,
            Value::Array(aliases.keys_for(&task.key).into_iter().map(text).collect()),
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
            parent,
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
) -> Result<Log, Error> {
    Change::Create(create, Vec::new()).stage(staging, schema, ty, origin, time)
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
