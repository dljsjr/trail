use std::collections::{BTreeMap, BTreeSet};

use trail_entity::{CheckedRead, Entity, Identity, Project, Read, Task};
use trail_id::EntityId;
use trail_identity_labels::{Identities, IdentityNames};
use trail_keys::{DisplayKeys, ProjectKey, TaskKeyEntry, TaskKeyRow, TaskRef};
use trail_object_id::ObjectId;
use trail_op::{EntityType, OrderedRecords};
use trail_schema::{Schema, UNASSIGNED, UNASSIGNED_NAME};
use trail_store::{Snapshot, Store, StoredLog};

use crate::{
    Error, Label, ProjectView, RuleConflict, StoreView, TaskSummary, TaskView, conflicts::labeled,
    rule_conflict,
};

pub struct ProjectState {
    identities: BTreeMap<EntityId, Read<Identity>>,
    projects: BTreeMap<EntityId, Read<Project>>,
}

pub struct State {
    catalog: ProjectState,
    tasks: BTreeMap<EntityId, StoredTask>,
}

struct StoredTask {
    read: Read<Task>,
    object_id: ObjectId,
}

#[derive(Clone, Copy)]
pub struct TaskRow<'a> {
    pub(crate) state: &'a State,
    stored: &'a StoredTask,
    pub(crate) entry: TaskKeyEntry<'a>,
}

impl TaskKeyRow for TaskRow<'_> {
    fn key_entry(&self) -> TaskKeyEntry<'_> {
        self.entry
    }
}

impl<'a> TaskRow<'a> {
    pub fn read(&self) -> &'a Read<Task> {
        &self.stored.read
    }

    /// The tree that held this task's log in the row's snapshot.
    pub fn object_id(&self) -> ObjectId {
        self.stored.object_id
    }

    fn project_label(&self) -> Label {
        Label {
            id: self.read().entity.placement.project,
            name: Some(self.entry.project_key.to_string()),
        }
    }
}

impl ProjectState {
    pub fn read(store: &Store, schema: &Schema) -> Result<Self, Error> {
        Self::read_snapshot(&store.head()?.project_snapshot()?, schema)
    }

    pub fn read_snapshot(snapshot: &Snapshot<'_>, schema: &Schema) -> Result<Self, Error> {
        Self::read_using(snapshot, schema, &mut |ty| snapshot.logs(ty))
    }

    fn read_using(
        snapshot: &Snapshot<'_>,
        schema: &Schema,
        logs: &mut impl FnMut(EntityType) -> Result<Vec<StoredLog>, trail_store::Error>,
    ) -> Result<Self, Error> {
        Ok(Self {
            identities: load(
                schema,
                snapshot,
                logs(EntityType::Identity)?,
                trail_entity::identity,
                |read, _| read,
            )?,
            projects: load(
                schema,
                snapshot,
                logs(EntityType::Project)?,
                trail_entity::project,
                |read, _| read,
            )?,
        })
    }

    pub fn identity(&self, id: EntityId) -> Option<&Read<Identity>> {
        self.identities.get(&id)
    }

    pub fn projects(&self) -> impl Iterator<Item = &Read<Project>> {
        self.projects.values()
    }
}

impl State {
    pub fn read(store: &Store, schema: &Schema) -> Result<Self, Error> {
        Self::read_snapshot(&store.snapshot()?, schema)
    }

    pub fn read_snapshot(snapshot: &Snapshot<'_>, schema: &Schema) -> Result<Self, Error> {
        Self::read_using(snapshot, schema, |ty| snapshot.logs(ty))
    }

    pub(crate) fn read_using(
        snapshot: &Snapshot<'_>,
        schema: &Schema,
        mut logs: impl FnMut(EntityType) -> Result<Vec<StoredLog>, trail_store::Error>,
    ) -> Result<Self, Error> {
        Ok(Self {
            catalog: ProjectState::read_using(snapshot, schema, &mut logs)?,
            tasks: load(
                schema,
                snapshot,
                logs(EntityType::Task)?,
                trail_entity::task,
                |read, object_id| StoredTask { read, object_id },
            )?,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.catalog.identities.is_empty()
            && self.catalog.projects.is_empty()
            && self.tasks.is_empty()
    }

    pub fn project_state(&self) -> &ProjectState {
        &self.catalog
    }

    pub fn task(&self, id: EntityId) -> Option<&Read<Task>> {
        self.tasks.get(&id).map(|stored| &stored.read)
    }

    pub fn task_row(&self, id: EntityId) -> Result<Option<TaskRow<'_>>, Error> {
        self.tasks
            .get(&id)
            .map(|stored| self.row(stored))
            .transpose()
    }

    pub fn tasks(&self) -> impl Iterator<Item = &Task> {
        self.tasks.values().map(|stored| &stored.read.entity)
    }

    pub(crate) fn key_entry<'a>(&'a self, task: &'a Task) -> Result<TaskKeyEntry<'a>, Error> {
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

    fn row<'a>(&'a self, stored: &'a StoredTask) -> Result<TaskRow<'a>, Error> {
        Ok(TaskRow {
            state: self,
            stored,
            entry: self.key_entry(&stored.read.entity)?,
        })
    }

    fn task_rows(&self) -> Result<Vec<TaskRow<'_>>, Error> {
        self.tasks.values().map(|stored| self.row(stored)).collect()
    }

    pub fn select_task(&self, reference: &TaskRef) -> Result<TaskRow<'_>, Error> {
        Ok(DisplayKeys::new(&self.task_rows()?)
            .resolve_row(reference)
            .copied()?)
    }

    fn require_project_key(&self, id: EntityId) -> Result<&ProjectKey, Error> {
        self.catalog
            .projects
            .get(&id)
            .map(|read| &read.entity.key)
            .ok_or(Error::UnnamedProject(id))
    }

    pub fn project_label(&self, id: EntityId) -> Result<Label, Error> {
        Ok(Label {
            id,
            name: Some(self.require_project_key(id)?.to_string()),
        })
    }

    pub fn view(&self, schema: &Schema) -> Result<StoreView, Error> {
        let projects = self
            .catalog
            .projects()
            .map(|read| ProjectView::from(&read.entity))
            .collect();
        let tasks = self.task_views(schema, |_, _| true)?;
        Ok(StoreView { tasks, projects })
    }

    pub fn task_summaries(
        &self,
        include: impl Fn(&Task, &ProjectKey) -> bool,
    ) -> Result<Vec<TaskSummary>, Error> {
        let rows = self.task_rows()?;
        let selected: Vec<_> = rows
            .iter()
            .filter(|row| include(&row.read().entity, row.entry.project_key))
            .collect();
        if selected.is_empty() {
            return Ok(Vec::new());
        }
        let wanted: BTreeSet<_> = selected
            .iter()
            .flat_map(|row| {
                let task = &row.read().entity;
                std::iter::once(task.id).chain(task_peers(task))
            })
            .collect();
        let keys = DisplayKeys::new(&rows).keys_matching(|id| wanted.contains(&id));
        let identities = self.identity_labels();
        selected
            .into_iter()
            .map(|row| {
                let task = &row.read().entity;
                let key = keys.get(&task.id).ok_or(Error::Unnamed(task.id))?;
                Ok(task_summary_with_key(
                    task,
                    key,
                    row.project_label(),
                    &keys,
                    &identities,
                ))
            })
            .collect()
    }

    pub fn task_views(
        &self,
        schema: &Schema,
        include: impl Fn(&Task, &ProjectKey) -> bool,
    ) -> Result<Vec<TaskView>, Error> {
        let rows = self.task_rows()?;
        let named = named_rows(&rows);
        let selected: Vec<_> = named
            .iter()
            .filter(|(row, _)| include(&row.read().entity, row.entry.project_key))
            .collect();
        if selected.is_empty() {
            return Ok(Vec::new());
        }
        let keys = names_by_id(&named);
        let selected_ids: BTreeSet<_> = selected.iter().map(|(row, _)| row.entry.id).collect();
        let identities = self.identity_labels();
        let mut rule_conflicts =
            self.rule_conflicts(schema, &keys, |id| selected_ids.contains(&id))?;
        Ok(selected
            .into_iter()
            .map(|(row, key)| {
                let task = &row.read().entity;
                task_view_with_key(
                    task,
                    key,
                    row.project_label(),
                    &keys,
                    &identities,
                    rule_conflicts.remove(&task.id).unwrap_or_default(),
                )
            })
            .collect())
    }

    pub(crate) fn rule_conflicts(
        &self,
        schema: &Schema,
        keys: &BTreeMap<EntityId, impl AsRef<str>>,
        includes: impl Fn(EntityId) -> bool,
    ) -> Result<BTreeMap<EntityId, Vec<RuleConflict>>, Error> {
        let facts = |task| trail_rules::TaskFacts::of(schema, task);
        let violations = trail_rules::active(schema, self.tasks().map(facts), |id| {
            self.task(id)
                .map(|read| &read.entity.status)
                .ok_or(Error::Unnamed(id))
        })?;
        let relevant = violations
            .into_iter()
            .filter(|violation| rule_conflict::involves(violation, &includes));
        rule_conflict::labeled(relevant, keys)
    }

    /// What each identity can be called, for reading and writing references.
    pub fn identity_names(&self) -> Identities<'_> {
        self.identity_names_including(None)
    }

    pub(crate) fn identity_names_including<'a>(
        &'a self,
        new_author: Option<(EntityId, IdentityNames<'a>)>,
    ) -> Identities<'a> {
        identity_names(
            self.identities()
                .map(|(id, identity)| {
                    (
                        id,
                        IdentityNames {
                            name: identity.name.as_str(),
                            aliases: identity.aliases.iter().map(String::as_str).collect(),
                        },
                    )
                })
                .chain(new_author),
        )
    }

    /// The label of each identity that doesn't need its full id.
    pub fn identity_labels(&self) -> BTreeMap<EntityId, String> {
        self.identity_names().labels().collect()
    }

    pub(crate) fn identities(&self) -> impl Iterator<Item = (EntityId, &Identity)> {
        self.catalog
            .identities
            .iter()
            .map(|(&id, read)| (id, &read.entity))
    }
}

pub(crate) fn identity_names<'a>(
    known: impl Iterator<Item = (EntityId, IdentityNames<'a>)>,
) -> Identities<'a> {
    known
        .chain([(
            UNASSIGNED,
            IdentityNames {
                name: UNASSIGNED_NAME,
                aliases: Vec::new(),
            },
        )])
        .collect()
}

pub(crate) fn task_peers(task: &Task) -> impl Iterator<Item = EntityId> + '_ {
    task.relations
        .values()
        .flatten()
        .copied()
        .chain(task.placement.parent)
}

fn named_rows<'a>(rows: &'a [TaskRow<'a>]) -> Vec<(&'a TaskRow<'a>, String)> {
    let mut named = Vec::with_capacity(rows.len());
    DisplayKeys::new(rows).for_each_key(|row, key| named.push((row, key)));
    named.sort_unstable_by_key(|(row, _)| row.entry.id);
    named
}

fn names_by_id<'a>(named: &'a [(&TaskRow<'_>, String)]) -> BTreeMap<EntityId, &'a str> {
    named
        .iter()
        .map(|(row, key)| (row.entry.id, key.as_str()))
        .collect()
}

pub(crate) fn task_view_with_key(
    task: &Task,
    key: &str,
    project: Label,
    keys: &BTreeMap<EntityId, impl AsRef<str>>,
    identities: &BTreeMap<EntityId, String>,
    rule_conflicts: Vec<RuleConflict>,
) -> TaskView {
    TaskView {
        summary: task_summary_with_key(task, key, project, keys, identities),
        legacy_keys: task.legacy_keys.clone(),
        conflicts: labeled(&task.conflicts, identities),
        rule_conflicts,
    }
}

pub(crate) fn task_summary_with_key(
    task: &Task,
    key: &str,
    project: Label,
    keys: &BTreeMap<EntityId, impl AsRef<str>>,
    identities: &BTreeMap<EntityId, String>,
) -> TaskSummary {
    let identity = |id| Label::of(id, identities);
    TaskSummary {
        id: task.id,
        key: key.to_owned(),
        project,
        kind: task.placement.kind.clone(),
        parent: task.placement.parent.map(|id| Label::of(id, keys)),
        title: task.title.clone(),
        status: task.status.clone(),
        priority: task.priority.clone(),
        resolution: task.resolution.clone(),
        assignee: identity(task.assignee),
        reporter: identity(task.reporter),
        body: task.body.clone(),
        relations: task
            .relations
            .iter()
            .map(|(relation, peers)| (relation.clone(), labels_in_order(peers, keys)))
            .collect(),
        created_at: task.created_at,
        updated_at: task.updated_at,
    }
}

/// The label of each of `ids`, in the order of what they show.
fn labels_in_order(
    ids: &BTreeSet<EntityId>,
    names: &BTreeMap<EntityId, impl AsRef<str>>,
) -> Vec<Label> {
    let mut labels: Vec<_> = ids.iter().map(|&id| Label::of(id, names)).collect();
    labels.sort_by_cached_key(Label::full);
    labels
}

fn load<T: Entity, R>(
    schema: &Schema,
    snapshot: &Snapshot<'_>,
    logs: Vec<StoredLog>,
    read: impl Fn(&Schema, EntityId, OrderedRecords) -> Result<CheckedRead<T>, trail_entity::Error>,
    keep: impl Fn(Read<T>, ObjectId) -> R,
) -> Result<BTreeMap<EntityId, R>, Error> {
    logs.into_iter()
        .map(|stored| {
            let entity = stored.entity;
            let object_id = stored.object_id();
            let read = read_stored(schema, stored, &read, |kind, target| {
                snapshot.contains(kind, target)
            })?;
            Ok((entity, keep(read, object_id)))
        })
        .collect()
}

pub(crate) fn read_stored<T: Entity>(
    schema: &Schema,
    stored: StoredLog,
    read: impl FnOnce(&Schema, EntityId, OrderedRecords) -> Result<CheckedRead<T>, trail_entity::Error>,
    contains: impl Fn(EntityType, EntityId) -> bool,
) -> Result<Read<T>, Error> {
    let id = stored.entity;
    let Read { log, entity } = read(schema, id, stored.records)?;
    let log = log
        .check_references(contains)
        .map_err(|source| trail_entity::Error::Log { entity: id, source })?;
    Ok(Read { log, entity })
}
