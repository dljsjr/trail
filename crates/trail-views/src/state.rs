use std::collections::{BTreeMap, BTreeSet};

use trail_config::MinKeyLength;
use trail_entity::{Identity, Project, Read, Task};
use trail_id::EntityId;
use trail_identity_labels::{Identities, IdentityNames};
use trail_keys::{DisplayKeys, ProjectKey, TaskKeyEntry};
use trail_layout::Tips;
use trail_op::{EntityType, Record};
use trail_schema::{Schema, UNASSIGNED, UNASSIGNED_NAME};
use trail_store::{Snapshot, Store};

use crate::{Error, Label, ProjectView, StoreView, TaskView, conflicts::labeled};

pub struct State {
    identities: BTreeMap<EntityId, Read<Identity>>,
    projects: BTreeMap<EntityId, Read<Project>>,
    tasks: BTreeMap<EntityId, Read<Task>>,
    minimum: MinKeyLength,
    tips: Tips,
}

impl State {
    pub fn read(store: &Store, schema: &Schema) -> Result<Self, Error> {
        let identities = store.snapshot(EntityType::Identity)?;
        let projects = store.snapshot(EntityType::Project)?;
        let tasks = store.snapshot(EntityType::Task)?;
        Self::from_snapshots(store, schema, identities, projects, tasks)
    }

    pub fn read_at(store: &Store, schema: &Schema, tips: &Tips) -> Result<Self, Error> {
        let identities = store.snapshot_at(EntityType::Identity, tips.identities)?;
        let projects = store.snapshot_at(EntityType::Project, tips.projects)?;
        let tasks = store.snapshot_at(EntityType::Task, tips.tasks)?;
        Self::from_snapshots(store, schema, identities, projects, tasks)
    }

    /// Whether the store still has every commit that `recorded` names.
    pub fn has_commits(store: &Store, recorded: &Tips) -> Result<bool, Error> {
        for commit in [recorded.identities, recorded.projects, recorded.tasks]
            .into_iter()
            .flatten()
        {
            if !store.has_commit(commit)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn from_snapshots(
        store: &Store,
        schema: &Schema,
        identities: Snapshot<'_>,
        projects: Snapshot<'_>,
        tasks: Snapshot<'_>,
    ) -> Result<Self, Error> {
        let tips = Tips {
            identities: identities.tip(),
            tasks: tasks.tip(),
            projects: projects.tip(),
        };
        Ok(Self {
            identities: load(schema, &identities, trail_entity::identity)?,
            projects: load(schema, &projects, trail_entity::project)?,
            tasks: load(schema, &tasks, trail_entity::task)?,
            minimum: store.config().min_key_length,
            tips,
        })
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

    pub fn tips(&self) -> &Tips {
        &self.tips
    }

    pub fn min_key_length(&self) -> MinKeyLength {
        self.minimum
    }

    /// The key of the project `id`, if this repository has the project.
    pub fn project_key(&self, id: EntityId) -> Option<&ProjectKey> {
        self.projects.get(&id).map(|read| &read.entity.key)
    }

    pub fn key_entries(&self) -> Vec<TaskKeyEntry<'_>> {
        self.tasks
            .values()
            .map(|read| TaskKeyEntry {
                id: read.entity.id,
                project_key: self.project_key(read.entity.placement.project),
                legacy_keys: read.entity.legacy_keys.as_deref().unwrap_or_default(),
            })
            .collect()
    }

    pub fn task_keys(&self) -> BTreeMap<EntityId, String> {
        DisplayKeys::new(&self.key_entries(), self.min_key_length()).display_keys()
    }

    pub fn project_label(&self, id: EntityId) -> Label {
        Label {
            id,
            name: self.project_key(id).map(ToString::to_string),
        }
    }

    pub fn view(&self) -> Result<StoreView, Error> {
        let keys = self.task_keys();
        let identities = self.identity_labels();
        let tasks = self
            .tasks
            .values()
            .map(|read| self.task_view(&read.entity, &keys, &identities))
            .collect::<Result<_, _>>()?;
        let projects = self
            .projects
            .values()
            .map(|read| project_view(&read.entity, &identities))
            .collect::<Result<_, _>>()?;
        Ok(StoreView {
            tasks,
            projects,
            min_key_length: self.minimum,
            tips: self.tips,
        })
    }

    /// What each identity can be called, for reading and writing references.
    pub fn identity_names(&self) -> Identities<'_> {
        let known = self
            .identities
            .iter()
            .map(|(&id, read)| IdentityNames {
                id,
                name: Some(read.entity.name.as_str()),
                aliases: read.entity.aliases.iter().map(String::as_str).collect(),
            })
            .chain([IdentityNames {
                id: UNASSIGNED,
                name: Some(UNASSIGNED_NAME),
                aliases: Vec::new(),
            }])
            .collect();
        Identities::new(known, self.minimum)
    }

    /// The label of each identity that doesn't need its full id.
    pub fn identity_labels(&self) -> BTreeMap<EntityId, String> {
        self.identity_names().labels().collect()
    }

    fn task_view(
        &self,
        task: &Task,
        keys: &BTreeMap<EntityId, String>,
        identities: &BTreeMap<EntityId, String>,
    ) -> Result<TaskView, Error> {
        let identity = |id| Label::of(id, identities);
        Ok(TaskView {
            id: task.id,
            key: keys.get(&task.id).ok_or(Error::Unnamed(task.id))?.clone(),
            project: self.project_label(task.placement.project),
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
            created_at: task.created_at,
            updated_at: task.updated_at,
        })
    }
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
    read: impl Fn(&Schema, EntityId, Vec<Record>) -> Result<Read<T>, trail_entity::Error>,
) -> Result<BTreeMap<EntityId, Read<T>>, Error> {
    snapshot
        .logs()?
        .into_iter()
        .map(|stored| Ok((stored.entity, read(schema, stored.entity, stored.records)?)))
        .collect()
}
