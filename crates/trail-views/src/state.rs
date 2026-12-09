use std::collections::{BTreeMap, BTreeSet};

use trail_entity::{Identity, Project, Read, Task};
use trail_id::EntityId;
use trail_identity_labels::{Identities, IdentityNames};
use trail_keys::{DisplayKeys, ProjectKey, ResolveError, TaskKeyEntry, TaskKeyRow, TaskRef};
use trail_object_id::ObjectId;
use trail_op::{EntityType, OrderedRecords};
use trail_schema::{CheckedLog, Schema, UNASSIGNED, UNASSIGNED_NAME};
use trail_store::{Snapshot, Store, StoredLog};

use crate::{
    Error, Label, ProjectView, RuleConflict, StoreView, TaskView, conflicts::labeled, rule_conflict,
};

pub struct State {
    identities: BTreeMap<EntityId, Read<Identity>>,
    projects: BTreeMap<EntityId, Read<Project>>,
    tasks: BTreeMap<EntityId, Read<Task>>,
    tip: ObjectId,
}

pub struct TaskNames<'a> {
    rows: Vec<NamedTask<'a>>,
}

#[derive(Clone, Copy)]
struct TaskRow<'a> {
    read: &'a Read<Task>,
    entry: TaskKeyEntry<'a>,
}

impl TaskKeyRow for TaskRow<'_> {
    fn key_entry(&self) -> TaskKeyEntry<'_> {
        self.entry
    }
}

#[derive(Clone)]
pub struct NamedTask<'a> {
    row: TaskRow<'a>,
    key: String,
}

impl TaskKeyRow for NamedTask<'_> {
    fn key_entry(&self) -> TaskKeyEntry<'_> {
        self.row.entry
    }
}

impl<'a> NamedTask<'a> {
    pub fn read(&self) -> &'a Read<Task> {
        self.row.read
    }

    pub fn key(&self) -> &str {
        &self.key
    }
}

impl<'a> TaskNames<'a> {
    pub fn select(&self, reference: &TaskRef) -> Result<&NamedTask<'a>, ResolveError> {
        DisplayKeys::new(&self.rows).resolve_row(reference)
    }
}

impl State {
    pub fn read(store: &Store, schema: &Schema) -> Result<Self, Error> {
        Self::read_at(store, schema, store.tip()?)
    }

    pub fn read_at(store: &Store, schema: &Schema, tip: ObjectId) -> Result<Self, Error> {
        Self::read_snapshot(&store.snapshot_at(tip)?, schema)
    }

    pub fn read_snapshot(snapshot: &Snapshot<'_>, schema: &Schema) -> Result<Self, Error> {
        Ok(Self {
            identities: load(
                schema,
                snapshot,
                EntityType::Identity,
                trail_entity::identity,
            )?,
            projects: load(schema, snapshot, EntityType::Project, trail_entity::project)?,
            tasks: load(schema, snapshot, EntityType::Task, trail_entity::task)?,
            tip: snapshot.tip(),
        })
    }

    pub fn is_empty(&self) -> bool {
        self.identities.is_empty() && self.projects.is_empty() && self.tasks.is_empty()
    }

    pub fn identity(&self, id: EntityId) -> Option<&Read<Identity>> {
        self.identities.get(&id)
    }

    pub fn project(&self, id: EntityId) -> Option<&Read<Project>> {
        self.projects.get(&id)
    }

    pub fn projects(&self) -> impl Iterator<Item = &Read<Project>> {
        self.projects.values()
    }

    pub fn task(&self, id: EntityId) -> Option<&Read<Task>> {
        self.tasks.get(&id)
    }

    pub fn tasks(&self) -> impl Iterator<Item = &Task> {
        self.tasks.values().map(|read| &read.entity)
    }

    pub fn tip(&self) -> ObjectId {
        self.tip
    }

    /// The key of the project `id`, if this repository has the project.
    pub fn project_key(&self, id: EntityId) -> Option<&ProjectKey> {
        self.projects.get(&id).map(|read| &read.entity.key)
    }

    fn key_entry<'a>(&'a self, task: &'a Task) -> Result<TaskKeyEntry<'a>, Error> {
        Ok(TaskKeyEntry {
            id: task.id,
            project_key: self.require_project_key(task.placement.project)?,
            legacy_keys: task.legacy_keys.as_deref().unwrap_or_default(),
        })
    }

    pub fn key_entries(&self) -> Result<Vec<TaskKeyEntry<'_>>, Error> {
        self.tasks().map(|task| self.key_entry(task)).collect()
    }

    pub fn task_keys(&self) -> Result<BTreeMap<EntityId, String>, Error> {
        Ok(DisplayKeys::new(&self.key_entries()?).display_keys())
    }

    pub fn task_names(&self) -> Result<TaskNames<'_>, Error> {
        let rows = self
            .tasks
            .values()
            .map(|read| {
                Ok(TaskRow {
                    read,
                    entry: self.key_entry(&read.entity)?,
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        Ok(TaskNames {
            rows: DisplayKeys::new(&rows)
                .labeled_rows()
                .into_iter()
                .map(|(&row, key)| NamedTask { row, key })
                .collect(),
        })
    }

    pub fn select_task(&self, reference: &TaskRef) -> Result<NamedTask<'_>, Error> {
        Ok(self.task_names()?.select(reference)?.clone())
    }

    fn require_project_key(&self, id: EntityId) -> Result<&ProjectKey, Error> {
        self.project_key(id).ok_or(Error::UnnamedProject(id))
    }

    pub fn project_label(&self, id: EntityId) -> Result<Label, Error> {
        Ok(Label {
            id,
            name: Some(self.require_project_key(id)?.to_string()),
        })
    }

    pub fn view(&self, schema: &Schema) -> Result<StoreView, Error> {
        let keys = self.task_keys()?;
        let identities = self.identity_labels();
        let facts = |task| trail_rules::TaskFacts::of(schema, task);
        let violations = trail_rules::active(schema, self.tasks().map(facts), |id| {
            self.task(id)
                .map(|read| facts(&read.entity))
                .ok_or(Error::Unnamed(id))
        })?;
        let mut rule_conflicts = rule_conflict::labeled(violations, &keys)?;
        let tasks = self
            .tasks()
            .map(|task| {
                task_view(
                    task,
                    self.project_label(task.placement.project)?,
                    &keys,
                    &identities,
                    rule_conflicts.remove(&task.id).unwrap_or_default(),
                )
            })
            .collect::<Result<_, _>>()?;
        let projects = self
            .projects
            .values()
            .map(|read| project_view(&read.entity, &identities))
            .collect::<Result<_, _>>()?;
        Ok(StoreView {
            tasks,
            projects,
            tip: self.tip,
        })
    }

    /// What each identity can be called, for reading and writing references.
    pub fn identity_names(&self) -> Identities<'_> {
        identity_names(self.identities().map(|(id, identity)| IdentityNames {
            id,
            name: Some(identity.name.as_str()),
            aliases: identity.aliases.iter().map(String::as_str).collect(),
        }))
    }

    /// The label of each identity that doesn't need its full id.
    pub fn identity_labels(&self) -> BTreeMap<EntityId, String> {
        self.identity_names().labels().collect()
    }

    pub(crate) fn identities(&self) -> impl Iterator<Item = (EntityId, &Identity)> {
        self.identities.iter().map(|(&id, read)| (id, &read.entity))
    }
}

pub(crate) fn identity_names<'a>(known: impl Iterator<Item = IdentityNames<'a>>) -> Identities<'a> {
    Identities::new(
        known
            .chain([IdentityNames {
                id: UNASSIGNED,
                name: Some(UNASSIGNED_NAME),
                aliases: Vec::new(),
            }])
            .collect(),
    )
}

pub(crate) fn task_view(
    task: &Task,
    project: Label,
    keys: &BTreeMap<EntityId, String>,
    identities: &BTreeMap<EntityId, String>,
    rule_conflicts: Vec<RuleConflict>,
) -> Result<TaskView, Error> {
    let identity = |id| Label::of(id, identities);
    Ok(TaskView {
        id: task.id,
        key: keys.get(&task.id).ok_or(Error::Unnamed(task.id))?.clone(),
        project,
        kind: task.placement.kind.clone(),
        parent: task.placement.parent.map(|id| Label::of(id, keys)),
        title: task.title.clone(),
        status: task.status.clone(),
        priority: task.priority.clone(),
        resolution: task.resolution.clone(),
        assignee: identity(task.assignee),
        reporter: identity(task.reporter),
        legacy_keys: task.legacy_keys.clone(),
        body: task.body.clone(),
        relations: task
            .relations
            .iter()
            .map(|(relation, peers)| (relation.clone(), labels_in_order(peers, keys)))
            .collect(),
        conflicts: labeled(task.id, &task.conflicts, EntityType::Task, identities)?,
        rule_conflicts,
        created_at: task.created_at,
        updated_at: task.updated_at,
    })
}

fn project_view(
    project: &Project,
    identities: &BTreeMap<EntityId, String>,
) -> Result<ProjectView, Error> {
    Ok(ProjectView {
        id: project.id,
        key: project.key.clone(),
        name: project.name.clone(),
        description: project.description.clone(),
        when_to_read: project.when_to_read.clone(),
        status: project.status.clone(),
        body: project.body.clone(),
        conflicts: labeled(
            project.id,
            &project.conflicts,
            EntityType::Project,
            identities,
        )?,
        created_at: project.created_at,
        updated_at: project.updated_at,
    })
}

/// The label of each of `ids`, in the order of what they show.
fn labels_in_order(ids: &BTreeSet<EntityId>, names: &BTreeMap<EntityId, String>) -> Vec<Label> {
    let mut labels: Vec<_> = ids.iter().map(|&id| Label::of(id, names)).collect();
    labels.sort_by_cached_key(Label::full);
    labels
}

fn load<T>(
    schema: &Schema,
    snapshot: &Snapshot<'_>,
    ty: EntityType,
    read: impl Fn(&Schema, EntityId, OrderedRecords) -> Result<Read<T, CheckedLog>, trail_entity::Error>,
) -> Result<BTreeMap<EntityId, Read<T>>, Error> {
    snapshot
        .logs(ty)?
        .into_iter()
        .map(|stored| {
            let entity = stored.entity;
            let read = read_stored(schema, stored, &read, |kind, target| {
                snapshot.contains(kind, target)
            })?;
            Ok((entity, read))
        })
        .collect()
}

pub(crate) fn read_stored<T>(
    schema: &Schema,
    stored: StoredLog,
    read: impl FnOnce(
        &Schema,
        EntityId,
        OrderedRecords,
    ) -> Result<Read<T, CheckedLog>, trail_entity::Error>,
    contains: impl Fn(EntityType, EntityId) -> bool,
) -> Result<Read<T>, Error> {
    let id = stored.entity;
    let Read { log, entity } = read(schema, id, stored.records)?;
    let log = log
        .check_references(contains)
        .map_err(|source| trail_entity::Error::Log { entity: id, source })?;
    Ok(Read { log, entity })
}
