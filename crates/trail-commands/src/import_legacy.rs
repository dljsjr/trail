mod aliases;

use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use trail_id::EntityId;
use trail_jcs::Value;
use trail_legacy::{LegacyKey, Participant, Project, Snapshot, SourcePath, Task};
use trail_object_id::ObjectId;
use trail_op::{EntityType, ImportPath, ImportProvenance, Timestamp};
use trail_payload::{Assignment, Create, Placement, Relation, RelationType};
use trail_schema::{History, Schema, UNASSIGNED, fields};
use trail_store::{NewOrigin, Staging};
use trail_views::State;

use crate::{
    Error, IdentityConfig, Session, now,
    write::{Author, Change, Previous},
};
use aliases::Aliases;

#[derive(Clone, Copy)]
pub enum ImportMode {
    Preview,
    Publish,
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("This destination already has Trail data")]
    Nonempty,
    #[error("No legacy projects were found in the selected task directory: {0}")]
    Empty(SourcePath),
    #[error("Legacy move `{origin}` ends at missing task `{target}`: {path}")]
    MissingMoveTarget {
        origin: String,
        target: String,
        path: ImportPath,
    },
    #[error("Legacy move `{origin}` reaches a cycle at `{at}`: {path}")]
    MoveCycle {
        origin: String,
        at: String,
        path: ImportPath,
    },
    #[error("The creation time is outside the range Trail supports: {0}")]
    Timestamp(ImportPath),
    #[error("Legacy task `{task}` names missing task `{peer}` in `{relation}`")]
    MissingPeer {
        task: String,
        relation: RelationType,
        peer: String,
    },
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

impl<C: IdentityConfig> Session<C> {
    pub fn import_legacy(
        &mut self,
        source: &Snapshot,
        mode: ImportMode,
    ) -> Result<ImportReport, Error> {
        if source.projects().is_empty() {
            return Err(ImportError::Empty(source.root().clone()).into());
        }
        let aliases = Aliases::resolve(source)?;
        let identities = match mode {
            ImportMode::Preview => {
                let mut staging = self.store.staging()?;
                let state = State::read_snapshot(staging.snapshot(), &self.schema)?;
                check_destination(&state)?;
                let plan =
                    self.plan_legacy_import(source, &aliases, &state, &mut staging, now()?)?;
                staging.check()?;
                plan.identities
            }
            ImportMode::Publish => {
                // Capture the time before waiting for the lock, but refuse a bad destination first.
                let time = now();
                let mut lock = self
                    .store
                    .lock(|message| self.diagnostics.progress(message))?;
                let mut txn = lock.txn()?;
                let state = State::read_snapshot(txn.staging().snapshot(), &self.schema)?;
                check_destination(&state)?;
                let time = time?;
                let PlannedImport { author, identities } =
                    self.plan_legacy_import(source, &aliases, &state, txn.staging(), time)?;
                author.commit(
                    txn,
                    &self.clone_config,
                    self.observer.as_mut(),
                    time,
                    "Import legacy tasks",
                    self.diagnostics.as_ref(),
                )?;
                identities
            }
        };
        Ok(import_report(source, identities))
    }

    fn plan_legacy_import(
        &self,
        source: &Snapshot,
        aliases: &Aliases<'_>,
        state: &State,
        staging: &mut Staging<'_>,
        time: Timestamp,
    ) -> Result<PlannedImport, Error> {
        let schema = &self.schema;
        let author = Author::load(&self.clone_config, schema, state, staging, time)?;
        let (prepared, identities) = prepare_people(staging, schema, source, author.id, time)?;
        let mut projects = Vec::new();
        for PreparedProject { project, families } in prepared {
            let (create, time) = project_payload(project, source)?;
            let id = stage_create(
                staging,
                schema,
                EntityType::Project,
                create,
                import_origin(source.commit(), &project.path, author.id),
                time,
            )?;
            projects.push((id.log().entity(), families));
        }
        stage_tasks(
            staging,
            schema,
            source.commit(),
            aliases,
            projects,
            author.id,
        )?;
        Ok(PlannedImport { author, identities })
    }
}

struct PlannedImport {
    author: Author,
    identities: usize,
}

fn check_destination(state: &State) -> Result<(), Error> {
    if !state.is_empty() {
        return Err(ImportError::Nonempty.into());
    }
    Ok(())
}

fn import_report(source: &Snapshot, identities: usize) -> ImportReport {
    let mut relations = ImportRelations::default();
    let mut parent_links = 0;
    let mut tasks = 0;
    let mut archived_tasks = 0;
    for family in source.projects().iter().flat_map(Project::families) {
        parent_links += family.children().len();
        for task in family.tasks() {
            tasks += 1;
            archived_tasks += usize::from(task.archived);
            relations.blocked_by += task.blocked_by.len();
            relations.depends_on += task.depends_on.len();
            relations.related += task.related.len();
        }
    }
    ImportReport {
        commit: source.commit(),
        path: source.root().as_str().to_owned(),
        projects: source.projects().len(),
        tasks,
        archived_tasks,
        moved_keys: source.moves().len(),
        identities,
        parent_links,
        relations,
    }
}

type TaskTargets<'source> = BTreeMap<&'source LegacyKey, EntityId>;

struct StagedTask<'source> {
    source: &'source Task,
    log: History,
    time: Timestamp,
}

fn stage_tasks<'source>(
    staging: &mut Staging<'_>,
    schema: &Schema,
    commit: ObjectId,
    aliases: &Aliases<'_>,
    projects: Vec<(EntityId, Vec<PreparedFamily<'source>>)>,
    author: EntityId,
) -> Result<(), Error> {
    let mut targets = TaskTargets::new();
    let mut staged = Vec::new();
    let mut create = |prepared: PreparedTask<'source>, project, parent| {
        let task = prepared.source;
        let time = stored_time(task.created_at.as_millisecond(), &task.path)?;
        let log = stage_create(
            staging,
            schema,
            EntityType::Task,
            task_payload(&prepared, project, parent, aliases),
            import_origin(commit, &task.path, author),
            time,
        )?;
        let id = log.log().entity();
        targets.insert(&task.key, id);
        staged.push(StagedTask {
            source: task,
            log,
            time,
        });
        Ok::<_, Error>(id)
    };
    let mut children = Vec::new();
    for (project, families) in projects {
        for family in families {
            let parent = create(family.task, project, None)?;
            children.extend(
                family
                    .children
                    .into_iter()
                    .map(|task| (task, project, parent)),
            );
        }
    }
    // Children wait for their parents. Their own diagnostics still follow the scan.
    children.sort_unstable_by_key(|(task, _, _)| task.source.source_order());
    for (child, project, parent) in children {
        create(child, project, Some(parent))?;
    }

    staged.sort_unstable_by_key(|row| row.source.source_order());
    for row in staged {
        let assignments = relations(row.source, schema, &targets, aliases)?;
        if !assignments.is_empty() {
            let before = Previous {
                log: &row.log,
                conflicts: &[],
            };
            Change::Edit(before, assignments).stage(
                staging,
                schema,
                EntityType::Task,
                NewOrigin::Command(author),
                row.time,
            )?;
        }
    }
    Ok(())
}

fn relations(
    task: &Task,
    schema: &Schema,
    targets: &TaskTargets<'_>,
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
            let id = targets.get(aliases.target(peer)).copied().ok_or_else(|| {
                ImportError::MissingPeer {
                    task: task.key.as_str().to_owned(),
                    relation: relation.clone(),
                    peer: peer.as_str().to_owned(),
                }
            })?;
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

struct PreparedProject<'source> {
    project: &'source Project,
    families: Vec<PreparedFamily<'source>>,
}

struct PreparedFamily<'source> {
    task: PreparedTask<'source>,
    children: Vec<PreparedTask<'source>>,
}

struct PreparedTask<'source> {
    source: &'source Task,
    reporter: EntityId,
    assignee: Option<EntityId>,
}

impl<'source> PreparedTask<'source> {
    fn new(
        source: &'source Task,
        mut intern: impl FnMut(&'source Participant) -> Result<EntityId, Error>,
    ) -> Result<Self, Error> {
        let reporter = intern(&source.reporter)?;
        let assignee = source.assignee.as_ref().map(intern).transpose()?;
        Ok(Self {
            source,
            reporter,
            assignee,
        })
    }
}

fn prepare_people<'source>(
    staging: &mut Staging<'_>,
    schema: &Schema,
    source: &'source Snapshot,
    author: EntityId,
    time: Timestamp,
) -> Result<(Vec<PreparedProject<'source>>, usize), Error> {
    let mut people = BTreeMap::new();
    let mut intern = |person: &'source Participant| match people.entry(person.as_str()) {
        Entry::Occupied(entry) => Ok(*entry.get()),
        Entry::Vacant(entry) => {
            let name = *entry.key();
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
                NewOrigin::Command(author),
                time,
            )?;
            Ok(*entry.insert(id.log().entity()))
        }
    };
    let projects = source
        .projects()
        .iter()
        .map(|project| {
            let families = project
                .families()
                .iter()
                .map(|family| {
                    let task = PreparedTask::new(family.task(), &mut intern)?;
                    let children = family
                        .children()
                        .iter()
                        .map(|child| PreparedTask::new(child, &mut intern))
                        .collect::<Result<_, _>>()?;
                    Ok::<_, Error>(PreparedFamily { task, children })
                })
                .collect::<Result<_, _>>()?;
            Ok::<_, Error>(PreparedProject { project, families })
        })
        .collect::<Result<_, _>>()?;
    Ok((projects, people.len()))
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
    prepared: &PreparedTask<'_>,
    project: EntityId,
    parent: Option<EntityId>,
    aliases: &Aliases<'_>,
) -> Create {
    let task = prepared.source;
    let assignee = prepared.assignee.unwrap_or(UNASSIGNED);
    let mut fields = BTreeMap::from([
        (fields::TITLE, text(task.title.as_str())),
        (fields::STATUS, text(task.status.as_str())),
        (fields::PRIORITY, text(task.priority.as_str())),
        (fields::REPORTER, text(prepared.reporter.to_string())),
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
) -> Result<History, Error> {
    Change::Create(create, Vec::new()).stage(staging, schema, ty, origin, time)
}

fn import_origin(commit: ObjectId, path: &ImportPath, author: EntityId) -> NewOrigin {
    NewOrigin::Import {
        author,
        provenance: ImportProvenance::from_path(commit, path.clone()),
    }
}

fn stored_time(millis: i64, path: &ImportPath) -> Result<Timestamp, Error> {
    u64::try_from(millis)
        .ok()
        .and_then(|value| value.try_into().ok())
        .ok_or_else(|| ImportError::Timestamp(path.clone()).into())
}

fn text(value: impl Into<String>) -> Value {
    Value::String(value.into())
}
