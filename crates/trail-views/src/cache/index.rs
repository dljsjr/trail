use std::{
    collections::{BTreeMap, BTreeSet},
    convert::Infallible,
};

use trail_entity::{Identity, Task};
use trail_id::EntityId;
use trail_identity_labels::IdentityNames;
use trail_keys::{DisplayKeys, ProjectKey, TaskKeyEntry};
use trail_list_index::{IdentityRow, Index, TaskRow};
use trail_op::EntityType;
use trail_payload::RelationType;
use trail_rules::{Edge, Query, RuleRow};
use trail_schema::{Schema, TaskResolution, TaskStatus};

use crate::{
    Error, Label, State, TaskView, rule_conflict,
    state::{identity_names, task_view_with_key},
};

pub(super) fn build(state: &State, schema: &Schema) -> Index {
    Index {
        tasks: state
            .tasks()
            .map(|task| (task.id, task_row(schema, task)))
            .collect(),
        projects: state
            .project_state()
            .projects()
            .map(|read| (read.entity.id, read.entity.key.to_string()))
            .collect(),
        identities: state
            .identities()
            .map(|(id, identity)| (id, identity_row(identity)))
            .collect(),
    }
}

pub(super) fn task_row(schema: &Schema, task: &Task) -> TaskRow {
    TaskRow {
        project: task.placement.project,
        status: task.status.as_str().to_owned(),
        resolution: task
            .resolution
            .as_ref()
            .map(|word| word.as_str().to_owned()),
        parent: task.placement.parent,
        legacy_keys: task.legacy_keys.clone().unwrap_or_default(),
        blockers: task
            .relations
            .get(schema.blocker_relation())
            .cloned()
            .unwrap_or_default(),
        dependencies: task
            .relations
            .get(schema.dependency_relation())
            .cloned()
            .unwrap_or_default(),
    }
}

pub(super) fn identity_row(identity: &Identity) -> IdentityRow {
    IdentityRow {
        name: identity.name.as_str().to_owned(),
        aliases: identity.aliases.clone(),
    }
}

pub(super) struct Lookup<'a> {
    index: &'a Index,
    schema: &'a Schema,
    projects: BTreeMap<EntityId, ProjectKey>,
    facts: BTreeMap<EntityId, Facts<'a>>,
}

struct Facts<'a> {
    row: &'a TaskRow,
    status: &'a TaskStatus,
    resolution: Option<&'a TaskResolution>,
}

impl<'a> Lookup<'a> {
    pub(super) fn new(index: &'a Index, schema: &'a Schema) -> Option<Self> {
        Some(Self {
            index,
            schema,
            projects: index
                .projects
                .iter()
                .map(|(&id, key)| Some((id, key.parse().ok()?)))
                .collect::<Option<_>>()?,
            facts: index
                .tasks
                .iter()
                .map(|(&id, row)| {
                    Some((
                        id,
                        Facts {
                            row,
                            status: schema.stored_task_status(&row.status)?,
                            resolution: match row.resolution.as_deref() {
                                Some(word) => Some(schema.stored_task_resolution(word)?),
                                None => None,
                            },
                        },
                    ))
                })
                .collect::<Option<_>>()?,
        })
    }

    pub(super) fn key_entries(&self) -> Vec<TaskKeyEntry<'_>> {
        self.index
            .tasks
            .iter()
            .map(|(&id, row)| TaskKeyEntry {
                id,
                project_key: self.projects.get(&row.project),
                legacy_keys: &row.legacy_keys,
            })
            .collect()
    }

    pub(super) fn view(
        &self,
        schema: &Schema,
        display: &DisplayKeys<'_>,
        key: &str,
        task: &Task,
    ) -> Result<TaskView, Error> {
        let keys = display.display_keys();
        let identities = identity_names(self.index.identities.iter().map(|(&id, row)| {
            (
                id,
                IdentityNames {
                    name: &row.name,
                    aliases: row.aliases.iter().map(String::as_str).collect(),
                },
            )
        }))
        .labels()
        .collect();
        let violations = match trail_rules::active(schema, self, [task.id]) {
            Ok(violations) => violations,
            Err(never) => match never {},
        };
        let conflicts = rule_conflict::labeled(violations, &keys, |id| {
            self.index
                .tasks
                .get(&id)
                .is_some_and(|task| self.projects.contains_key(&task.project))
        })?
        .remove(&task.id)
        .unwrap_or_default();
        let project = task.placement.project;
        let label = self.projects.get(&project);
        Ok(task_view_with_key(
            task,
            key,
            Label {
                id: project,
                name: label.map(ToString::to_string),
            },
            &keys,
            &identities,
            conflicts,
            |kind, id| match kind {
                EntityType::Task => self.index.tasks.contains_key(&id),
                EntityType::Project => self.projects.contains_key(&id),
                EntityType::Identity => self.index.identities.contains_key(&id),
            },
        ))
    }
}

impl Query for Lookup<'_> {
    type Error = Infallible;

    fn row(&self, id: EntityId) -> Result<Option<RuleRow>, Self::Error> {
        Ok(self.facts.get(&id).map(|facts| RuleRow {
            status: facts.status.clone(),
            resolution: facts.resolution.cloned(),
            parent: facts.row.parent,
            relations: [
                self.schema.blocker_relation(),
                self.schema.dependency_relation(),
            ]
            .into_iter()
            .filter_map(|name| Some((name.clone(), self.peers(facts, name)?.clone())))
            .collect(),
        }))
    }

    fn edges_in(&self, target: EntityId, edge: Edge<'_>) -> Result<Vec<EntityId>, Self::Error> {
        Ok(self
            .facts
            .iter()
            .filter_map(|(&id, facts)| {
                let matches = match edge {
                    Edge::Parent => facts.row.parent == Some(target),
                    Edge::Relation(name) => self
                        .peers(facts, name)
                        .is_some_and(|peers| peers.contains(&target)),
                };
                matches.then_some(id)
            })
            .collect())
    }
}

impl Lookup<'_> {
    fn peers<'a>(&self, facts: &Facts<'a>, name: &RelationType) -> Option<&'a BTreeSet<EntityId>> {
        if name == self.schema.blocker_relation() {
            Some(&facts.row.blockers)
        } else if name == self.schema.dependency_relation() {
            Some(&facts.row.dependencies)
        } else {
            None
        }
    }
}
