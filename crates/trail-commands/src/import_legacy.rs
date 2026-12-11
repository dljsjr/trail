mod aliases;

use std::{
    collections::{BTreeMap, BTreeSet, btree_map::Entry},
    time::SystemTime,
};

use trail_id::EntityId;
use trail_jcs::Value;
use trail_legacy::{LegacyKey, Participant, Project, Snapshot, SourcePath, Task};
use trail_object_id::ObjectId;
use trail_op::{EntityType, ImportPath, ImportProvenance, OrderedRecords, Timestamp};
use trail_payload::{Assignment, Create, Placement, Relation, RelationType};
use trail_schema::{LogError, Schema, UNASSIGNED, fields};
use trail_store::{NewOrigin, Staging};

use crate::{
    Error, IdentityConfig, Session, now, timestamp_at,
    write::{Author, Change, PlannedWrite, append_create, prepare},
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
                if !staging.snapshot()?.is_empty() {
                    return Err(ImportError::Nonempty.into());
                }
                let ts = now()?;
                let author = Author::load_with(&self.clone_config, |_| Ok(None), &mut staging, ts)?;
                let identities =
                    stage_import(source, &aliases, &mut staging, &self.schema, author.id, ts)?;
                check_preview(&staging, &self.schema)?;
                staging.check()?;
                identities
            }
            ImportMode::Publish => {
                // Capture the time before waiting for the lock, but refuse a bad destination first.
                let captured = SystemTime::now();
                self.with_writer(|writer, mut lock| {
                    writer
                        .with_empty_destination(&mut lock, |mut txn| {
                            let ts = timestamp_at(captured)?;
                            let author =
                                Author::load_with(writer.config, |_| Ok(None), txn.staging(), ts)?;
                            let identities = stage_import(
                                source,
                                &aliases,
                                txn.staging(),
                                writer.schema,
                                author.id,
                                ts,
                            )?;
                            let (prepared, hints) = prepare(txn, writer.schema, |_, _| false)?;
                            Ok((
                                identities,
                                PlannedWrite {
                                    prepared,
                                    hints,
                                    author,
                                    ts,
                                    message: "Import legacy tasks",
                                },
                            ))
                        })?
                        .ok_or_else(|| ImportError::Nonempty.into())
                })?
            }
        };
        Ok(import_report(source, identities))
    }
}

fn stage_import(
    source: &Snapshot,
    aliases: &Aliases<'_>,
    staging: &mut Staging<'_>,
    schema: &Schema,
    author: EntityId,
    time: Timestamp,
) -> Result<usize, Error> {
    let (prepared, identities) = prepare_people(staging, source, author, time)?;
    let mut projects = Vec::new();
    for PreparedProject { project, families } in prepared {
        let (create, time) = project_payload(project, source)?;
        let id = append_create(
            staging,
            EntityType::Project,
            create,
            import_origin(source.commit(), &project.path, author),
            time,
        )?;
        projects.push((id, families));
    }
    stage_tasks(staging, schema, source.commit(), aliases, projects, author)?;
    Ok(identities)
}

fn check_preview(staging: &Staging<'_>, schema: &Schema) -> Result<(), Error> {
    // An import into an empty destination stages complete new logs, even
    // for tasks with forward links added in a second batch.
    for (kind, appended) in staging.appended() {
        let entity = appended.entity();
        let staged = |source| Error::StagedLog { entity, source };
        let records = OrderedRecords::new(appended.records().cloned())
            .map_err(LogError::from)
            .map_err(staged)?;
        let added = records.iter().len();
        let log = schema.read_log(kind, entity, records).map_err(staged)?;
        log.check_written_references(added, |kind, id| staging.contains_staged(kind, id))
            .map_err(staged)?;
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
    id: EntityId,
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
        let id = append_create(
            staging,
            EntityType::Task,
            task_payload(&prepared, project, parent, aliases),
            import_origin(commit, &task.path, author),
            time,
        )?;
        targets.insert(&task.key, id);
        staged.push(StagedTask {
            source: task,
            id,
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
            Change::Edit(row.id, Vec::new(), assignments).append_task(
                staging,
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
            let id = append_create(
                staging,
                EntityType::Identity,
                create,
                NewOrigin::Command(author),
                time,
            )?;
            Ok(*entry.insert(id))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_checks_references_without_preparing_a_tree() {
        let repo = trail_testkit::GixFixture::new();
        let ts = Timestamp::EPOCH;
        let meta = crate::commit_meta("Trail", "trail@example.com", ts, "Set up Trail");
        let store = trail_store::Store::init(repo.open(), &meta, |_| {}).unwrap();
        let mut staging = store.staging().unwrap();
        let missing = EntityId::from_bytes([1; 32]);
        let create =
            trail_project::Draft::new("APP".parse().unwrap(), "App".parse().unwrap(), None, None)
                .create();
        let project = append_create(
            &mut staging,
            EntityType::Project,
            create,
            NewOrigin::Command(missing),
            ts,
        )
        .unwrap();

        let result = check_preview(&staging, &Schema::format_1());

        assert!(
            matches!(result, Err(Error::StagedLog { entity, source: LogError::MissingReference { kind: EntityType::Identity, target, .. } })
            if entity == project && target == missing)
        );
        assert!(store.snapshot().unwrap().is_empty());
    }
}
