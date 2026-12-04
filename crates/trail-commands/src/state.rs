use std::collections::BTreeMap;

use trail_config::MinKeyLength;
use trail_id::EntityId;
use trail_identity_labels::{Identities, IdentityNames};
use trail_jcs::Value;
use trail_keys::{DisplayKeys, ProjectKey, TaskKeyEntry};
use trail_layout::Tips;
use trail_log::Log;
use trail_op::EntityType;
use trail_payload::FieldName;
use trail_projection::{Projection, project};
use trail_schema::{Schema, UNASSIGNED, UNASSIGNED_NAME, fields};
use trail_store::{Snapshot, Store};

use crate::{
    ConflictView, Error, Label, ProjectView, RelationView, StoreView, TaskView, conflicts::labeled,
};

pub(crate) struct Entity {
    pub log: Log,
    pub projection: Projection,
}

pub(crate) struct State {
    pub identities: BTreeMap<EntityId, Entity>,
    pub projects: BTreeMap<EntityId, Entity>,
    pub tasks: BTreeMap<EntityId, Entity>,
    pub project_keys: BTreeMap<EntityId, ProjectKey>,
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
        let identities = load(schema, EntityType::Identity, &identities)?;
        let projects = load(schema, EntityType::Project, &projects)?;
        let project_keys = projects
            .iter()
            .filter_map(|(&id, project)| {
                Some((id, text(&project.projection, &fields::KEY)?.parse().ok()?))
            })
            .collect();
        Ok(Self {
            identities,
            projects,
            tasks: load(schema, EntityType::Task, &tasks)?,
            project_keys,
            minimum: store.config().min_key_length,
            tips,
        })
    }

    pub fn entity(&self, ty: EntityType, id: EntityId) -> Option<&Entity> {
        match ty {
            EntityType::Identity => self.identities.get(&id),
            EntityType::Project => self.projects.get(&id),
            EntityType::Task => self.tasks.get(&id),
        }
    }

    pub fn tips(&self) -> &Tips {
        &self.tips
    }

    pub fn min_key_length(&self) -> MinKeyLength {
        self.minimum
    }

    pub fn key_entries(&self) -> Vec<TaskKeyEntry<'_>> {
        self.tasks
            .values()
            .map(|entity| {
                let task = &entity.projection;
                TaskKeyEntry {
                    id: task.entity,
                    project_key: task
                        .placement
                        .as_ref()
                        .and_then(|p| self.project_keys.get(&p.project)),
                    legacy_key: text(task, &fields::LEGACY_KEY),
                }
            })
            .collect()
    }

    pub fn task_keys(&self) -> BTreeMap<EntityId, String> {
        DisplayKeys::new(&self.key_entries(), self.min_key_length()).display_keys()
    }

    pub fn project_label(&self, id: EntityId) -> Label {
        Label {
            id,
            name: self.project_keys.get(&id).map(ToString::to_string),
        }
    }

    pub fn view(&self) -> StoreView {
        let keys = self.task_keys();
        let identities = self.identity_labels();
        let tasks = self
            .tasks
            .values()
            .map(|task| {
                self.task_view(
                    &task.projection,
                    &keys,
                    &identities,
                    labeled(
                        &task.projection.open_conflicts,
                        EntityType::Task,
                        &identities,
                    ),
                )
            })
            .collect();
        let projects = self
            .projects
            .values()
            .map(|project| {
                self.project_view(
                    &project.projection,
                    labeled(
                        &project.projection.open_conflicts,
                        EntityType::Project,
                        &identities,
                    ),
                )
            })
            .collect();
        StoreView {
            tasks,
            projects,
            min_key_length: self.minimum,
            tips: self.tips,
        }
    }

    /// What each identity can be called, for reading and writing references.
    pub fn identity_names(&self) -> Identities<'_> {
        let known = self
            .identities
            .iter()
            .map(|(&id, identity)| IdentityNames {
                id,
                name: text(&identity.projection, &fields::NAME),
                aliases: strings(&identity.projection, &fields::ALIASES),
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
        task: &Projection,
        keys: &BTreeMap<EntityId, String>,
        identities: &BTreeMap<EntityId, String>,
        conflicts: Vec<ConflictView>,
    ) -> TaskView {
        let identity_label = |name| identity_reference(task.fields.get(&name)?, identities);
        TaskView {
            id: task.entity,
            key: keys[&task.entity].clone(),
            project: task
                .placement
                .as_ref()
                .map(|p| self.project_label(p.project)),
            kind: task.placement.as_ref().map(|p| p.kind.clone()),
            parent: task
                .placement
                .as_ref()
                .and_then(|p| p.parent)
                .map(|id| task_label(id, keys)),
            assignee: identity_label(fields::ASSIGNEE),
            reporter: identity_label(fields::REPORTER),
            fields: task.fields.clone(),
            body: task.body.clone(),
            relations: task
                .relations
                .iter()
                .map(|link| RelationView {
                    relation: link.relation.clone(),
                    peer: task_label(link.peer, keys),
                })
                .collect(),
            conflicts,
            created_at: task.created_at,
            updated_at: task.updated_at,
        }
    }

    fn project_view(&self, project: &Projection, conflicts: Vec<ConflictView>) -> ProjectView {
        ProjectView {
            id: project.entity,
            key: self.project_keys.get(&project.entity).cloned(),
            fields: project.fields.clone(),
            body: project.body.clone(),
            conflicts,
            created_at: project.created_at,
            updated_at: project.updated_at,
        }
    }
}

pub(crate) fn task_label(id: EntityId, keys: &BTreeMap<EntityId, String>) -> Label {
    Label {
        id,
        name: keys.get(&id).cloned(),
    }
}

/// The label of the id in an identity field (storage spec 5.1).
pub(crate) fn identity_reference(
    value: &Value,
    names: &BTreeMap<EntityId, String>,
) -> Option<Label> {
    let id = value.as_str()?.parse().ok()?;
    Some(Label {
        id,
        name: names.get(&id).cloned(),
    })
}

fn load(
    schema: &Schema,
    ty: EntityType,
    snapshot: &Snapshot<'_>,
) -> Result<BTreeMap<EntityId, Entity>, Error> {
    snapshot
        .logs()?
        .into_iter()
        .map(|stored| {
            let log = schema
                .read_log(ty, stored.entity, stored.records)
                .map_err(|source| Error::Log {
                    entity: stored.entity,
                    source,
                })?;
            let projection = project(&log);
            Ok((stored.entity, Entity { log, projection }))
        })
        .collect()
}

pub(crate) fn text<'a>(projection: &'a Projection, field: &FieldName) -> Option<&'a str> {
    projection.fields.get(field)?.as_str()
}

/// The strings of a field that holds a list of them.
fn strings<'a>(projection: &'a Projection, field: &FieldName) -> Vec<&'a str> {
    match projection.fields.get(field) {
        Some(Value::Array(values)) => values.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}
