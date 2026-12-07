use std::collections::BTreeMap;

use trail_cache_file::Text;
use trail_entity::Task;
use trail_id::EntityId;
use trail_identity_labels::IdentityNames;
use trail_keys::{DisplayKeys, ProjectKey, TaskKeyEntry};
use trail_list_index::{IdentityRow, Index, TaskRow};
use trail_op::EntityType;
use trail_rules::TaskFacts;
use trail_schema::Schema;

use crate::{
    Error, Label, State, TaskView, rule_conflict,
    state::{identity_names, task_view},
};

pub(super) fn build(state: &State, schema: &Schema) -> Index {
    Index {
        tasks: state
            .tasks()
            .map(|task| {
                let facts = TaskFacts::of(schema, task);
                (
                    Text(task.id),
                    TaskRow {
                        project: Text(task.placement.project),
                        status: facts.status.as_str().to_owned(),
                        resolution: facts.resolution.map(|word| word.as_str().to_owned()),
                        parent: facts.parent.map(Text),
                        legacy_keys: task.legacy_keys.clone().unwrap_or_default(),
                        blockers: facts.blockers.cloned().unwrap_or_default(),
                        dependencies: facts.dependencies.cloned().unwrap_or_default(),
                    },
                )
            })
            .collect(),
        projects: state
            .projects()
            .map(|read| (Text(read.entity.id), read.entity.key.to_string()))
            .collect(),
        identities: state
            .identities()
            .map(|(id, identity)| {
                (
                    Text(id),
                    IdentityRow {
                        name: identity.name.as_str().to_owned(),
                        aliases: identity.aliases.clone(),
                    },
                )
            })
            .collect(),
    }
}

pub(super) struct Lookup<'a> {
    index: &'a Index,
    projects: BTreeMap<EntityId, ProjectKey>,
    facts: Vec<TaskFacts<'a>>,
}

impl<'a> Lookup<'a> {
    pub(super) fn new(index: &'a Index, schema: &'a Schema) -> Option<Self> {
        Some(Self {
            index,
            projects: index
                .projects
                .iter()
                .map(|(&Text(id), key)| Some((id, key.parse().ok()?)))
                .collect::<Option<_>>()?,
            facts: index
                .tasks
                .iter()
                .map(|(&Text(id), row)| {
                    Some(TaskFacts {
                        id,
                        parent: row.parent.map(|id| id.0),
                        status: schema.stored_task_status(&row.status)?,
                        resolution: match row.resolution.as_deref() {
                            Some(word) => Some(schema.stored_task_resolution(word)?),
                            None => None,
                        },
                        blockers: Some(&row.blockers),
                        dependencies: Some(&row.dependencies),
                    })
                })
                .collect::<Option<_>>()?,
        })
    }

    pub(super) fn key_entries(&self) -> Option<Vec<TaskKeyEntry<'_>>> {
        self.index
            .tasks
            .iter()
            .map(|(&Text(id), row)| {
                Some(TaskKeyEntry {
                    id,
                    project_key: self.projects.get(&row.project.0)?,
                    legacy_keys: &row.legacy_keys,
                })
            })
            .collect()
    }

    pub(super) fn contains(&self, kind: EntityType, id: EntityId) -> bool {
        match kind {
            EntityType::Task => self.index.tasks.contains_key(&Text(id)),
            EntityType::Project => self.projects.contains_key(&id),
            EntityType::Identity => self.index.identities.contains_key(&Text(id)),
        }
    }

    pub(super) fn view(
        &self,
        schema: &Schema,
        display: &DisplayKeys<'_>,
        task: &Task,
    ) -> Result<TaskView, Error> {
        let keys = display.display_keys();
        let identities =
            identity_names(
                self.index
                    .identities
                    .iter()
                    .map(|(&Text(id), row)| IdentityNames {
                        id,
                        name: Some(&row.name),
                        aliases: row.aliases.iter().map(String::as_str).collect(),
                    }),
            )
            .labels()
            .collect();
        let violations = trail_rules::active(schema, self.facts.iter().copied(), |id| {
            self.facts
                .binary_search_by_key(&id, |facts| facts.id)
                .ok()
                .and_then(|index| self.facts.get(index).copied())
                .ok_or(Error::Unnamed(id))
        })?;
        let conflicts = rule_conflict::labeled(violations, &keys)?
            .remove(&task.id)
            .unwrap_or_default();
        let project = task.placement.project;
        let label = self
            .projects
            .get(&project)
            .ok_or(Error::UnnamedProject(project))?;
        task_view(
            task,
            Label {
                id: project,
                name: Some(label.to_string()),
            },
            &keys,
            &identities,
            conflicts,
        )
    }
}
