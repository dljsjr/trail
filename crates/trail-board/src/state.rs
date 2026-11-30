use std::collections::BTreeMap;

use trail_backend::Backend;
use trail_config::MinKeyLength;
use trail_id::EntityId;
use trail_jcs::Value;
use trail_keys::{BoardKeys, ProjectKey, TaskKeyEntry, unique_prefixes};
use trail_log::Log;
use trail_op::EntityType;
use trail_projection::{Projection, project};
use trail_store::{Snapshot, Store};

use crate::{BoardTips, BoardView, Error, Label, ProjectView, RelationView, TaskView};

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
    tips: BoardTips,
}

impl State {
    pub fn read<B: Backend>(store: &Store<B>) -> Result<Self, Error> {
        let identities = store.snapshot(EntityType::Identity)?;
        let projects = store.snapshot(EntityType::Project)?;
        let tasks = store.snapshot(EntityType::Task)?;
        let tips = BoardTips {
            identities: identities.tip().map(|tip| tip.to_string()),
            tasks: tasks.tip().map(|tip| tip.to_string()),
            projects: projects.tip().map(|tip| tip.to_string()),
        };
        let identities = load(EntityType::Identity, &identities)?;
        let projects = load(EntityType::Project, &projects)?;
        let project_keys = projects
            .iter()
            .filter_map(|(&id, project)| {
                Some((id, text(&project.projection, "key")?.parse().ok()?))
            })
            .collect();
        Ok(Self {
            identities,
            projects,
            tasks: load(EntityType::Task, &tasks)?,
            project_keys,
            minimum: store.config().min_key_length,
            tips,
        })
    }

    pub fn writable_task(&self, id: EntityId) -> Result<&Entity, Error> {
        let task = &self.tasks[&id];
        if task.log.holds_operations_not_understood() {
            let mut keys =
                BoardKeys::new(&self.key_entries(), self.min_key_length()).display_keys();
            let key = keys.remove(&id).expect("every task has a display key");
            return Err(Error::NewerData(key));
        }
        Ok(task)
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
                    legacy_key: text(task, "legacy_key"),
                }
            })
            .collect()
    }

    pub fn view(&self) -> BoardView {
        let keys = BoardKeys::new(&self.key_entries(), self.min_key_length()).display_keys();
        let identities = self.identity_labels();
        let tasks = self
            .tasks
            .values()
            .map(|task| self.task_view(&task.projection, &keys, &identities))
            .collect();
        let projects = self
            .projects
            .values()
            .map(|project| self.project_view(&project.projection))
            .collect();
        BoardView {
            tasks,
            projects,
            min_key_length: self.minimum,
            tips: self.tips.clone(),
        }
    }

    /// The name of each identity that has one, with the shortest unique id
    /// prefix added when other identities share the name (storage spec 13.4).
    fn identity_labels(&self) -> BTreeMap<EntityId, String> {
        let mut by_name: BTreeMap<&str, Vec<EntityId>> = BTreeMap::new();
        for (&id, identity) in &self.identities {
            if let Some(name) = text(&identity.projection, "name") {
                by_name.entry(name).or_default().push(id);
            }
        }
        let mut labels = BTreeMap::new();
        for (name, ids) in by_name {
            if let [id] = ids[..] {
                labels.insert(id, name.to_owned());
                continue;
            }
            for (id, prefix) in unique_prefixes(&ids, self.minimum) {
                labels.insert(id, format!("{name} ({prefix})"));
            }
        }
        labels
    }

    fn task_view(
        &self,
        task: &Projection,
        keys: &BTreeMap<EntityId, String>,
        identities: &BTreeMap<EntityId, String>,
    ) -> TaskView {
        let task_label = |id| Label {
            id,
            name: keys.get(&id).cloned(),
        };
        let identity_label = |field| {
            let id = text(task, field)?.parse().ok()?;
            Some(Label {
                id,
                name: identities.get(&id).cloned(),
            })
        };
        TaskView {
            id: task.entity,
            key: keys[&task.entity].clone(),
            project: task.placement.as_ref().map(|p| Label {
                id: p.project,
                name: self.project_keys.get(&p.project).map(ToString::to_string),
            }),
            kind: task.placement.as_ref().map(|p| p.kind.clone()),
            parent: task
                .placement
                .as_ref()
                .and_then(|p| p.parent)
                .map(task_label),
            assignee: identity_label("assignee"),
            reporter: identity_label("reporter"),
            fields: task.fields.clone(),
            body: task.body.clone(),
            relations: task
                .relations
                .iter()
                .map(|link| RelationView {
                    relation: link.relation.clone(),
                    peer: task_label(link.peer),
                })
                .collect(),
            created_at: task.created_at,
            updated_at: task.updated_at,
            holds_newer_data: task.holds_newer_data,
        }
    }

    fn project_view(&self, project: &Projection) -> ProjectView {
        ProjectView {
            id: project.entity,
            key: self.project_keys.get(&project.entity).cloned(),
            fields: project.fields.clone(),
            body: project.body.clone(),
            created_at: project.created_at,
            updated_at: project.updated_at,
            holds_newer_data: project.holds_newer_data,
        }
    }
}

fn load<B: Backend>(
    ty: EntityType,
    snapshot: &Snapshot<'_, B>,
) -> Result<BTreeMap<EntityId, Entity>, Error> {
    snapshot
        .logs()?
        .into_iter()
        .filter(|stored| stored.entity_type.as_str() == ty.as_str())
        .map(|stored| {
            let log =
                Log::new(&stored.entity_type, stored.records).map_err(|source| Error::Log {
                    entity: stored.entity,
                    source,
                })?;
            let projection = project(&log);
            Ok((stored.entity, Entity { log, projection }))
        })
        .collect()
}

pub(crate) fn text<'a>(projection: &'a Projection, field: &str) -> Option<&'a str> {
    match projection
        .fields
        .get(&field.parse().expect("known field names are valid"))
    {
        Some(Value::String(value)) => Some(value),
        _ => None,
    }
}
