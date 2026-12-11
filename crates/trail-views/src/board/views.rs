use std::collections::{BTreeMap, BTreeSet};

use trail_cache::{RowData, TaskRow};
use trail_entity::{Read, Task};
use trail_id::EntityId;
use trail_identity_labels::{Identities, IdentityNames};
use trail_keys::TaskRef;
use trail_op::EntityType;
use trail_task_md::TaskFile;

use super::PinnedBoard;
use crate::{
    Error, Label, RuleConflict, RuleTask, TaskSummary, TaskView,
    conflicts::labeled,
    file::task_file,
    render::{task_peers, task_summary_with_key},
    rule_conflict,
};

struct TaskLabels {
    key: String,
    project: Label,
    peers: BTreeMap<EntityId, String>,
}

impl PinnedBoard<'_> {
    pub fn task_with_body(&self, id: EntityId) -> Result<Option<Task>, Error> {
        let Some(row) = self.task(id)? else {
            return Ok(None);
        };
        let body = self.body(id)?.ok_or(trail_cache::Doubt)?;
        Ok(Some(row.into_task(id, body)))
    }

    pub fn task_view(&self, reference: &TaskRef) -> Result<TaskView, Error> {
        let id = self.resolve_task(reference)?;
        let row = self.task(id)?.ok_or(Error::Unnamed(id))?;
        let names = self.identities()?.names().labels().collect();
        let rules = self.labeled_rules([id])?.remove(&id).unwrap_or_default();
        self.view_for_row(id, row, &names, rules)
    }

    pub fn history_task(&self, reference: &TaskRef) -> Result<Read<Task>, Error> {
        let id = self.resolve_task(reference)?;
        let location = self
            .head
            .log_location(EntityType::Task, id)?
            .ok_or(Error::MissingCachedTask(id))?;
        let (entity, records) = location.read()?.into_parts();
        Ok(trail_entity::task(self.cache.schema(), entity, records)?)
    }

    pub fn all_task_views(&self) -> Result<Vec<TaskView>, Error> {
        self.views_for_rows(self.task_rows()?.collect::<Result<Vec<_>, _>>()?)
    }

    pub(super) fn task_rows(
        &self,
    ) -> Result<impl Iterator<Item = Result<(EntityId, TaskRow), Error>> + '_, Error> {
        Ok(self.cache.rows(EntityType::Task)?.map(|row| {
            let row = row?;
            match row.data {
                RowData::Task(task) => Ok((row.id, *task)),
                _ => Err(trail_cache::Doubt.into()),
            }
        }))
    }

    pub(super) fn views_for_rows(
        &self,
        rows: Vec<(EntityId, TaskRow)>,
    ) -> Result<Vec<TaskView>, Error> {
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let names = self.identities()?.names().labels().collect();
        let mut rules = self.labeled_rules(rows.iter().map(|(id, _)| *id))?;
        rows.into_iter()
            .map(|(id, row)| {
                self.view_for_row(id, row, &names, rules.remove(&id).unwrap_or_default())
            })
            .collect()
    }

    fn labeled_rules(
        &self,
        ids: impl IntoIterator<Item = EntityId>,
    ) -> Result<BTreeMap<EntityId, Vec<RuleConflict>>, Error> {
        let violations = trail_rules::active(self.cache.schema(), self, ids)?;
        rule_conflict::labeled_with(violations, |id| self.rule_label(id))
    }

    fn view_for_row(
        &self,
        id: EntityId,
        row: TaskRow,
        names: &BTreeMap<EntityId, String>,
        mut rule_conflicts: Vec<RuleConflict>,
    ) -> Result<TaskView, Error> {
        let body = self.body(id)?.ok_or(trail_cache::Doubt)?;
        let task = row.into_task(id, body);
        let summary = self.task_summary(&task, names, None)?;
        rule_conflicts.extend(rule_conflict::missing_references(&summary, |kind, id| {
            self.contains(kind, id)
        }));
        Ok(TaskView {
            summary,
            legacy_keys: task.legacy_keys,
            conflicts: labeled(&task.conflicts, names),
            rule_conflicts,
        })
    }

    /// The current editable file, without the advisory rule notes.
    pub fn edit_file(&self, task: &Task, identities: &Identities<'_>) -> Result<TaskFile, Error> {
        let labels = self.labels_for(task, None)?;
        let identities = identities.labels().collect();
        let summary = task_summary_with_key(
            task,
            &labels.key,
            labels.project,
            &labels.peers,
            &identities,
        );
        let conflicts = labeled(&task.conflicts, &identities);
        Ok(task_file(&summary, task.legacy_keys.as_deref(), &conflicts))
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
        self.task_summary(task, &names, Some(task))
    }

    pub(super) fn task_summary(
        &self,
        task: &Task,
        names: &BTreeMap<EntityId, String>,
        proposed: Option<&Task>,
    ) -> Result<TaskSummary, Error> {
        let labels = self.labels_for(task, proposed)?;
        Ok(task_summary_with_key(
            task,
            &labels.key,
            labels.project,
            &labels.peers,
            names,
        ))
    }

    fn labels_for(&self, task: &Task, proposed: Option<&Task>) -> Result<TaskLabels, Error> {
        let project = task.placement.project;
        let key = self.display_key_including(task.id, project, proposed)?;
        let mut peers = BTreeMap::new();
        for peer in task_peers(task).collect::<BTreeSet<_>>() {
            if peer == task.id {
                peers.insert(peer, key.clone());
            } else if let Some(row) = self.task(peer)? {
                let key = self.display_key_including(peer, row.placement.project, proposed)?;
                peers.insert(peer, key);
            }
        }
        Ok(TaskLabels {
            key,
            project: self.project_label(project)?,
            peers,
        })
    }

    pub fn project_label(&self, id: EntityId) -> Result<Label, Error> {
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
