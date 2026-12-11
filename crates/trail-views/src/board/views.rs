use std::collections::{BTreeMap, BTreeSet};

use trail_cache::{RowData, TaskRow};
use trail_entity::{Read, Task};
use trail_id::EntityId;
use trail_identity_labels::{Identities, IdentityNames};
use trail_keys::TaskRef;
use trail_op::EntityType;
use trail_task_md::TaskFile;

use super::{
    PinnedBoard,
    parents::{Location, Parents},
};
use crate::{
    Error, Label, RuleConflict, RuleTask, TaskSummary, TaskView,
    conflicts::labeled,
    file::task_file,
    render::{TaskLabels, task_peers, task_summary_with_key},
    rule_conflict,
};

impl PinnedBoard<'_> {
    pub fn task_from_row(&self, id: EntityId, row: TaskRow) -> Result<Task, Error> {
        Ok(row.into_task(id, self.require_body(id)?))
    }

    pub fn task_view(&self, reference: &TaskRef) -> Result<TaskView, Error> {
        let id = self.resolve_task(reference)?;
        let row = self.require_task(id)?;
        let names = self.identities()?.names().labels().collect();
        let rules = self.labeled_rules([id])?.remove(&id).unwrap_or_default();
        self.view_for_row(id, row, &names, rules, &Parents::new())
    }

    pub fn history_task(&self, reference: &TaskRef) -> Result<Read<Task>, Error> {
        let id = self.resolve_task(reference)?;
        let location = self
            .head
            .log_location(EntityType::Task, id)?
            .ok_or(trail_cache::Doubt)?;
        let (entity, records) = location.read()?.into_parts();
        Ok(trail_entity::task(self.cache.schema(), entity, records)?)
    }

    pub fn all_task_views(&self) -> Result<Vec<TaskView>, Error> {
        let rows = self.task_rows()?.collect::<Result<Vec<_>, _>>()?;
        let parents = rows.iter().map(|(id, row)| (*id, row.parent)).collect();
        self.views_for_rows(rows, &parents)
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
        parents: &Parents,
    ) -> Result<Vec<TaskView>, Error> {
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let names = self.identities()?.names().labels().collect();
        let mut rules = self.labeled_rules(rows.iter().map(|(id, _)| *id))?;
        rows.into_iter()
            .map(|(id, row)| {
                self.view_for_row(
                    id,
                    row,
                    &names,
                    rules.remove(&id).unwrap_or_default(),
                    parents,
                )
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
        parents: &Parents,
    ) -> Result<TaskView, Error> {
        let task = self.task_from_row(id, row)?;
        let summary = self.task_summary(&task, names, parents, None)?;
        if summary.divergent.is_some() {
            rule_conflicts.retain(|rule| !matches!(rule, RuleConflict::NestedSubtask { .. }));
        }
        let missing_parent = (!matches!(
            self.parent_type(task.parent),
            Some(EntityType::Task | EntityType::Project)
        ))
        .then_some(task.parent);
        rule_conflicts.extend(rule_conflict::missing_references(
            &summary,
            missing_parent,
            |kind, id| self.contains(kind, id),
        ));
        Ok(TaskView {
            summary,
            legacy_keys: task.legacy_keys,
            conflicts: labeled(&task.conflicts, names, |id| self.parent_label(id))?,
            rule_conflicts,
        })
    }

    /// The current editable file, without the advisory rule notes.
    pub fn edit_file(&self, task: &Task, identities: &Identities<'_>) -> Result<TaskFile, Error> {
        let identities = identities.labels().collect();
        let summary = self.task_summary(task, &identities, &Parents::new(), None)?;
        let conflicts = labeled(&task.conflicts, &identities, |id| self.parent_label(id))?;
        Ok(task_file(&summary, task.legacy_keys.as_deref(), &conflicts))
    }

    /// Names a staged task without reading its log or running the rules.
    pub fn proposed_task_summary(
        &self,
        task: &Task,
        new_author: Option<(EntityId, IdentityNames<'_>)>,
    ) -> Result<TaskSummary, Error> {
        let parents = [(task.id, task.parent)].into();
        self.staged_summary(task, new_author, &parents)
    }

    pub(super) fn staged_summary(
        &self,
        task: &Task,
        new_author: Option<(EntityId, IdentityNames<'_>)>,
        parents: &Parents,
    ) -> Result<TaskSummary, Error> {
        let rows = self.identities()?;
        let names = rows.names_including(new_author);
        let names = [task.assignee, task.reporter]
            .into_iter()
            .filter_map(|id| names.label(id).map(|label| (id, label)))
            .collect();
        self.task_summary(task, &names, parents, Some(task))
    }

    pub(super) fn task_summary(
        &self,
        task: &Task,
        names: &BTreeMap<EntityId, String>,
        parents: &Parents,
        proposed: Option<&Task>,
    ) -> Result<TaskSummary, Error> {
        let location = self.location(task.parent, parents)?;
        let project_id = location.project();
        let key = self
            .key_including(task.id, project_id, parents, proposed)?
            .unwrap_or_else(|| task.id.to_string());
        let parent = (parents.contains_key(&task.parent)
            || self.parent_type(task.parent) == Some(EntityType::Task))
        .then_some(task.parent);
        let mut peers = BTreeMap::new();
        for peer in task_peers(task).chain(parent).collect::<BTreeSet<_>>() {
            if peer == task.id {
                peers.insert(peer, key.clone());
            } else if parents.contains_key(&peer) || self.contains(EntityType::Task, peer) {
                let project = self
                    .location(self.parent_from(peer, parents)?, parents)?
                    .project();
                if let Some(key) = self.key_including(peer, project, parents, proposed)? {
                    peers.insert(peer, key);
                }
            }
        }
        let labels = TaskLabels {
            key,
            project: project_id.map(|id| self.project_label(id)).transpose()?,
            divergent: match location {
                Location::Divergent(cycle) => Some(cycle),
                _ => None,
            },
            parent: parent.map(|id| Label::of(id, &peers)),
            kind: self
                .cache
                .schema()
                .shown_task_kind(&task.kind, parent.is_some())
                .clone(),
            peers,
        };
        Ok(task_summary_with_key(task, labels, names))
    }

    fn parent_label(&self, id: EntityId) -> Result<crate::ParentLabel, Error> {
        Ok(match self.parent_type(id) {
            Some(EntityType::Project) => crate::ParentLabel::Project(self.project_label(id)?),
            _ => crate::ParentLabel::Parent(Label {
                id,
                name: self.task_key(id)?,
            }),
        })
    }

    pub fn project_label(&self, id: EntityId) -> Result<Label, Error> {
        Ok(Label {
            id,
            name: self.project(id)?.map(|row| row.key.to_string()),
        })
    }

    fn rule_label(&self, id: EntityId) -> Result<RuleTask, Error> {
        Ok(RuleTask {
            id,
            key: self.task_key(id)?,
        })
    }
}
