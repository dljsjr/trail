use std::collections::BTreeMap;

use trail_cache::{EdgeKind, TaskRow};
use trail_id::EntityId;
use trail_keys::{ProjectKey, TaskRef};
use trail_op::Timestamp;
use trail_schema::{Schema, TaskStatus};

use super::PinnedBoard;
use crate::{Error, TaskListRow, TaskSummary, TaskView};

impl PinnedBoard<'_, '_> {
    fn selected_rows(
        &self,
        project: Option<&ProjectKey>,
        status: Option<&TaskStatus>,
        parent: Option<&TaskRef>,
    ) -> Result<Vec<(EntityId, TaskRow)>, Error> {
        let parent = parent
            .map(|reference| self.resolve_task(reference))
            .transpose()?;
        let children = parent.map(|id| self.cache.edges_in(id, EdgeKind::Parent));
        let rows: Box<dyn Iterator<Item = Result<_, Error>>> = match children {
            Some(children) => Box::new(children.map(|id| {
                let row = self.task(id)?.ok_or(trail_cache::Doubt)?;
                if row.placement.parent != parent {
                    return Err(trail_cache::Doubt.into());
                }
                Ok((id, row))
            })),
            None => Box::new(self.task_rows()?),
        };
        let mut project_matches = BTreeMap::new();
        let mut selected = Vec::new();
        for row in rows {
            let (id, row) = row?;
            if status.is_some_and(|wanted| row.status != *wanted) {
                continue;
            }
            if let Some(wanted) = project {
                let project_id = row.placement.project;
                let matches = match project_matches.entry(project_id) {
                    std::collections::btree_map::Entry::Occupied(entry) => *entry.get(),
                    std::collections::btree_map::Entry::Vacant(entry) => *entry.insert(
                        self.project(project_id)?
                            .is_some_and(|row| row.key == *wanted),
                    ),
                };
                if !matches {
                    continue;
                }
            }
            selected.push((id, row));
        }
        Ok(selected)
    }

    pub fn task_list_rows(
        &self,
        project: Option<&ProjectKey>,
        status: Option<&TaskStatus>,
        parent: Option<&TaskRef>,
    ) -> Result<Vec<TaskListRow>, Error> {
        let mut rows = Vec::new();
        for (id, row) in self.selected_rows(project, status, parent)? {
            rows.push((
                row.created_at,
                TaskListRow {
                    key: self.task_key(id)?.ok_or(Error::Unnamed(id))?,
                    kind: row.placement.kind,
                    status: row.status,
                    priority: row.priority,
                    title: row.title,
                },
            ));
        }
        sort_oldest_first(&mut rows, |(created_at, row)| (*created_at, &row.key));
        Ok(rows.into_iter().map(|(_, row)| row).collect())
    }

    pub fn task_summaries(
        &self,
        project: Option<&ProjectKey>,
        status: Option<&TaskStatus>,
        parent: Option<&TaskRef>,
    ) -> Result<Vec<TaskSummary>, Error> {
        let rows = self.selected_rows(project, status, parent)?;
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let names = self.identities()?.names().labels().collect();
        rows.into_iter()
            .map(|(id, row)| {
                let body = self.body(id)?.ok_or(trail_cache::Doubt)?;
                self.task_summary(&row.into_task(id, body), &names, None)
            })
            .collect()
    }

    pub fn selected_task_views(
        &self,
        schema: &Schema,
        project: Option<&ProjectKey>,
        status: Option<&TaskStatus>,
        parent: Option<&TaskRef>,
    ) -> Result<Vec<TaskView>, Error> {
        self.views_for_rows(schema, self.selected_rows(project, status, parent)?)
    }
}

pub fn sort_oldest_first<T>(rows: &mut [T], order: impl Fn(&T) -> (Timestamp, &str)) {
    rows.sort_by(|left, right| order(left).cmp(&order(right)));
}
