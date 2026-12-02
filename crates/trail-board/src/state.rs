use std::collections::BTreeMap;

use trail_backend::Backend;
use trail_config::MinKeyLength;
use trail_id::EntityId;
use trail_jcs::Value;
use trail_keys::{BoardKeys, ProjectKey, TaskKeyEntry, unique_prefixes};
use trail_log::Log;
use trail_op::EntityType;
use trail_payload::FieldName;
use trail_projection::{Projection, project};
use trail_store::{Snapshot, Store};

use crate::{
    BoardTips, BoardView, ConflictView, Error, Label, ProjectView, RelationView, TaskView,
    conflicts::ConflictLabels,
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
    tips: BoardTips,
}

impl State {
    pub fn read<B: Backend>(store: &Store<B>) -> Result<Self, Error> {
        let identities = store.snapshot(EntityType::Identity)?;
        let projects = store.snapshot(EntityType::Project)?;
        let tasks = store.snapshot(EntityType::Task)?;
        Self::from_snapshots(store, identities, projects, tasks)
    }

    pub fn read_at<B: Backend>(store: &Store<B>, tips: &BoardTips) -> Result<Self, Error> {
        let identities = store.snapshot_at(EntityType::Identity, parse_tip(&tips.identities)?)?;
        let projects = store.snapshot_at(EntityType::Project, parse_tip(&tips.projects)?)?;
        let tasks = store.snapshot_at(EntityType::Task, parse_tip(&tips.tasks)?)?;
        Self::from_snapshots(store, identities, projects, tasks)
    }

    pub fn check_recorded_tips<B: Backend>(
        store: &Store<B>,
        recorded: &BoardTips,
        current: &BoardTips,
    ) -> Result<(), Error> {
        for (recorded, current) in [
            (&recorded.tasks, &current.tasks),
            (&recorded.projects, &current.projects),
            (&recorded.identities, &current.identities),
        ] {
            if recorded != current
                && let Some(commit) = parse_tip(recorded)?
            {
                store.parents(commit)?;
            }
        }
        Ok(())
    }

    fn from_snapshots<B: Backend>(
        store: &Store<B>,
        identities: Snapshot<'_, B>,
        projects: Snapshot<'_, B>,
        tasks: Snapshot<'_, B>,
    ) -> Result<Self, Error> {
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

    pub fn entity(&self, ty: EntityType, id: EntityId) -> Option<&Entity> {
        match ty {
            EntityType::Identity => self.identities.get(&id),
            EntityType::Project => self.projects.get(&id),
            EntityType::Task => self.tasks.get(&id),
        }
    }

    pub fn tips(&self) -> &BoardTips {
        &self.tips
    }

    pub fn writable_task(&self, id: EntityId) -> Result<&Entity, Error> {
        let task = &self.tasks[&id];
        if task.log.holds_operations_not_understood() {
            let mut keys = self.task_keys();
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

    pub fn task_keys(&self) -> BTreeMap<EntityId, String> {
        BoardKeys::new(&self.key_entries(), self.min_key_length()).display_keys()
    }

    pub fn project_label(&self, id: EntityId) -> Label {
        Label {
            id,
            name: self.project_keys.get(&id).map(ToString::to_string),
        }
    }

    pub fn view(&self) -> BoardView {
        let keys = self.task_keys();
        let identities = self.identity_labels();
        let labels = ConflictLabels {
            state: self,
            keys: &keys,
            identities: &identities,
        };
        let mut conflicts = self.conflicts_by_target();
        let mut take_conflicts = |id, task| {
            conflicts
                .remove(&id)
                .into_iter()
                .flatten()
                .map(|conflict| labels.view(conflict, task))
                .collect()
        };
        let tasks = self
            .tasks
            .values()
            .map(|task| {
                self.task_view(
                    &task.projection,
                    &keys,
                    &identities,
                    take_conflicts(task.projection.entity, true),
                )
            })
            .collect();
        let projects = self
            .projects
            .values()
            .map(|project| {
                self.project_view(
                    &project.projection,
                    take_conflicts(project.projection.entity, false),
                )
            })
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
    pub fn identity_labels(&self) -> BTreeMap<EntityId, String> {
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
        conflicts: Vec<ConflictView>,
    ) -> TaskView {
        let identity_label = |name: &str| {
            let name = name.parse().expect("known field names are valid");
            identity_reference(&name, task.fields.get(&name)?, identities)
        };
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
            assignee: identity_label("assignee"),
            reporter: identity_label("reporter"),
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
            holds_newer_data: task.holds_newer_data,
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
            holds_newer_data: project.holds_newer_data,
        }
    }
}

pub(crate) fn task_label(id: EntityId, keys: &BTreeMap<EntityId, String>) -> Label {
    Label {
        id,
        name: keys.get(&id).cloned(),
    }
}

/// The identity that a field value names, if the field holds identities and the
/// value is an id (storage spec 5.1).
pub(crate) fn identity_reference(
    field: &FieldName,
    value: &Value,
    names: &BTreeMap<EntityId, String>,
) -> Option<Label> {
    if !matches!(field.as_str(), "assignee" | "reporter") {
        return None;
    }
    let Value::String(text) = value else {
        return None;
    };
    let id = text.parse().ok()?;
    Some(Label {
        id,
        name: names.get(&id).cloned(),
    })
}

fn parse_tip<I: std::str::FromStr>(tip: &Option<String>) -> Result<Option<I>, Error> {
    tip.as_ref()
        .map(|id| id.parse().map_err(|_| Error::RecordedTip(id.clone())))
        .transpose()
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
