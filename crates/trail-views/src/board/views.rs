use std::collections::{BTreeMap, BTreeSet};

use trail_entity::Task;
use trail_id::EntityId;
use trail_identity_labels::IdentityNames;
use trail_keys::TaskRef;
use trail_op::EntityType;
use trail_schema::Schema;

use super::PinnedBoard;
use crate::{
    Error, Label, RuleTask, TaskSummary, TaskView, rule_conflict,
    state::{task_peers, task_summary_with_key, task_view_with_key},
};

struct TaskLabels {
    key: String,
    project: Label,
    peers: BTreeMap<EntityId, String>,
    identities: BTreeMap<EntityId, String>,
}

impl PinnedBoard<'_, '_> {
    pub fn task_with_body(&self, id: EntityId) -> Result<Option<Task>, Error> {
        let Some(row) = self.task(id)? else {
            return Ok(None);
        };
        let body = self.body(id)?.ok_or(trail_cache::Doubt)?;
        Ok(Some(row.into_task(id, body)))
    }

    pub fn task_view(&self, schema: &Schema, reference: &TaskRef) -> Result<TaskView, Error> {
        let id = self.resolve_task(reference)?;
        let task = self.task_with_body(id)?.ok_or(Error::Unnamed(id))?;
        let names = self.identities()?.names().labels().collect();
        let labels = self.labels_for(&task, names)?;
        let violations = trail_rules::active(schema, self, [id])?;
        let mut rules = rule_conflict::labeled_with(violations, |id| self.rule_label(id))?;
        Ok(task_view_with_key(
            &task,
            &labels.key,
            labels.project,
            &labels.peers,
            &labels.identities,
            rules.remove(&id).unwrap_or_default(),
            |kind, id| self.contains(kind, id),
        ))
    }

    /// Names a staged task without reading its log or running the rules.
    pub fn proposed_task_summary(
        &self,
        task: &Task,
        new_author: Option<(EntityId, IdentityNames<'_>)>,
    ) -> Result<TaskSummary, Error> {
        let rows = self.identities()?;
        let names = rows.names_including(new_author);
        let names = [task.assignee, task.reporter]
            .into_iter()
            .filter_map(|id| names.label(id).map(|label| (id, label)))
            .collect();
        let labels = self.labels_for(task, names)?;
        Ok(task_summary_with_key(
            task,
            &labels.key,
            labels.project,
            &labels.peers,
            &labels.identities,
        ))
    }

    fn labels_for(
        &self,
        task: &Task,
        identities: BTreeMap<EntityId, String>,
    ) -> Result<TaskLabels, Error> {
        let mut peers = BTreeMap::new();
        for peer in task_peers(task).collect::<BTreeSet<_>>() {
            if let Some(key) = self.task_key(peer)? {
                peers.insert(peer, key);
            }
        }
        let project = task.placement.project;
        Ok(TaskLabels {
            key: self.display_key_for(task.id, project)?,
            project: self.project_label(project)?,
            peers,
            identities,
        })
    }

    fn project_label(&self, id: EntityId) -> Result<Label, Error> {
        Ok(Label {
            id,
            name: self.project(id)?.map(|row| row.key.to_string()),
        })
    }

    fn rule_label(&self, id: EntityId) -> Result<RuleTask, Error> {
        let task = self.task(id)?.ok_or(Error::Unnamed(id))?;
        let project = task.placement.project;
        let key = if self.contains(EntityType::Project, project) {
            Some(self.display_key_for(id, project)?)
        } else {
            None
        };
        Ok(RuleTask { id, key })
    }
}
