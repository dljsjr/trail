use std::collections::BTreeMap;

use trail_cache::{EdgeKind, TaskRow};
use trail_id::EntityId;
use trail_keys::{ProjectKey, TaskRef};
use trail_op::Timestamp;
use trail_payload::Part;
use trail_schema::{TaskStatus, fields};

use super::{
    PinnedBoard,
    parents::{Location, Parents},
};
use crate::{Error, TaskListRow, TaskSummary, TaskView};

pub struct Scanned<T> {
    pub rows: Vec<T>,
    /// Divergent tasks seen before filtering the rows.
    pub divergent: usize,
}

struct Selection {
    rows: Vec<(EntityId, TaskRow, Location)>,
    parents: Parents,
    divergent: usize,
}

impl PinnedBoard<'_> {
    fn selected_rows(
        &self,
        project: Option<&ProjectKey>,
        status: Option<&TaskStatus>,
        parent: Option<&TaskRef>,
    ) -> Result<Selection, Error> {
        let parent = parent
            .map(|reference| self.resolve_task(reference))
            .transpose()?;
        let scanned: Vec<_> = match parent {
            Some(parent) => self
                .cache
                .edges_in(parent, EdgeKind::Parent)
                .map(|id| {
                    let row = self.require_task(id)?;
                    if row.parent != parent {
                        return Err(trail_cache::Doubt.into());
                    }
                    Ok((id, row))
                })
                .collect::<Result<_, Error>>()?,
            None => self.task_rows()?.collect::<Result<_, _>>()?,
        };
        let parents = scanned.iter().map(|(id, row)| (*id, row.parent)).collect();
        let mut project_matches = BTreeMap::new();
        let mut selected = Selection {
            rows: Vec::new(),
            parents,
            divergent: 0,
        };
        for (id, row) in scanned {
            let location = self.location(row.parent, &selected.parents)?;
            selected.divergent += usize::from(matches!(location, Location::Divergent(_)));
            if status.is_some_and(|wanted| row.status != *wanted) {
                continue;
            }
            if let Some(wanted) = project {
                let Some(project_id) = location.project() else {
                    continue;
                };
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
            selected.rows.push((id, row, location));
        }
        Ok(selected)
    }

    pub fn task_list_rows(
        &self,
        project: Option<&ProjectKey>,
        status: Option<&TaskStatus>,
        parent: Option<&TaskRef>,
    ) -> Result<Scanned<TaskListRow>, Error> {
        let Selection {
            rows: selected,
            parents,
            divergent,
        } = self.selected_rows(project, status, parent)?;
        let mut rows = Vec::new();
        for (id, row, location) in selected {
            let has_task_parent = self.contains(trail_op::EntityType::Task, row.parent);
            rows.push((
                row.created_at,
                TaskListRow {
                    key: self
                        .key_including(id, location.project(), &parents, None)?
                        .unwrap_or_else(|| id.to_string()),
                    kind: self
                        .cache
                        .schema()
                        .shown_task_kind(&row.kind, has_task_parent)
                        .clone(),
                    status: row.status,
                    priority: row.priority,
                    title: self
                        .show_citations(&Part::Field(fields::TITLE), row.title.as_str())?
                        .into_owned(),
                    divergent: matches!(location, Location::Divergent(_)),
                },
            ));
        }
        sort_oldest_first(&mut rows, |(created_at, row)| (*created_at, &row.key));
        Ok(Scanned {
            rows: rows.into_iter().map(|(_, row)| row).collect(),
            divergent,
        })
    }

    pub fn task_summaries(
        &self,
        project: Option<&ProjectKey>,
        status: Option<&TaskStatus>,
        parent: Option<&TaskRef>,
    ) -> Result<Scanned<TaskSummary>, Error> {
        let Selection {
            rows,
            parents,
            divergent,
        } = self.selected_rows(project, status, parent)?;
        let rows = if rows.is_empty() {
            Vec::new()
        } else {
            let names = self.identities()?.names().labels().collect();
            rows.into_iter()
                .map(|(id, row, _)| {
                    self.task_summary(&self.task_from_row(id, row)?, &names, &parents, None)
                })
                .collect::<Result<_, Error>>()?
        };
        Ok(Scanned { rows, divergent })
    }

    pub fn selected_task_views(
        &self,
        project: Option<&ProjectKey>,
        status: Option<&TaskStatus>,
        parent: Option<&TaskRef>,
    ) -> Result<Scanned<TaskView>, Error> {
        let Selection {
            rows,
            parents,
            divergent,
        } = self.selected_rows(project, status, parent)?;
        let rows = rows.into_iter().map(|(id, row, _)| (id, row)).collect();
        Ok(Scanned {
            rows: self.views_for_rows(rows, &parents)?,
            divergent,
        })
    }
}

pub fn sort_oldest_first<T>(rows: &mut [T], order: impl Fn(&T) -> (Timestamp, &str)) {
    rows.sort_by(|left, right| order(left).cmp(&order(right)));
}
