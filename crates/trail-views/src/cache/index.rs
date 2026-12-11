use std::{collections::BTreeMap, convert::Infallible};

use trail_entity::{Identity, Task};
use trail_id::EntityId;
use trail_identity_labels::IdentityNames;
use trail_keys::{DisplayKeys, ProjectKey, TaskKeyEntry};
use trail_list_index::{IdentityRow, Index, TaskRow};
use trail_op::EntityType;
use trail_rules::{Edge, Query, RuleRow, TaskFacts};
use trail_schema::Schema;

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
    let facts = TaskFacts::of(schema, task);
    TaskRow {
        project: task.placement.project,
        status: facts.status.as_str().to_owned(),
        resolution: facts.resolution.map(|word| word.as_str().to_owned()),
        parent: facts.parent,
        legacy_keys: task.legacy_keys.clone().unwrap_or_default(),
        blockers: facts.blockers.cloned().unwrap_or_default(),
        dependencies: facts.dependencies.cloned().unwrap_or_default(),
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
    facts: BTreeMap<EntityId, TaskFacts<'a>>,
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
                        TaskFacts {
                            id,
                            parent: row.parent,
                            status: schema.stored_task_status(&row.status)?,
                            resolution: match row.resolution.as_deref() {
                                Some(word) => Some(schema.stored_task_resolution(word)?),
                                None => None,
                            },
                            blockers: Some(&row.blockers),
                            dependencies: Some(&row.dependencies),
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
        let pairs = match trail_rules::active_pairs(schema, self, [task.id]) {
            Ok(violations) => violations,
            Err(never) => match never {},
        };
        let cycles = trail_rules::cycles(schema, self.facts.values().copied())
            .into_iter()
            .filter(|violation| rule_conflict::involves(violation, |id| id == task.id));
        let conflicts = rule_conflict::labeled(pairs.into_iter().chain(cycles), &keys, |id| {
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
            parent: facts.parent,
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
                    Edge::Parent => facts.parent == Some(target),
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
    fn peers<'a>(
        &self,
        facts: &TaskFacts<'a>,
        name: &trail_payload::RelationType,
    ) -> Option<&'a std::collections::BTreeSet<EntityId>> {
        if name == self.schema.blocker_relation() {
            facts.blockers
        } else if name == self.schema.dependency_relation() {
            facts.dependencies
        } else {
            None
        }
    }
}
