use trail_id::EntityId;
use trail_keys::{ProjectKey, TaskRef};
use trail_op::EntityType;
use trail_payload::{Assignment, Part};
use trail_rules::Destination;
use trail_schema::{Schema, TaskResolution, TaskStatus, UNASSIGNED};
use trail_store::NewOrigin;
use trail_task::{Changes, Draft, Edit, Parent};
use trail_views::{PinnedBoard, Scanned, TaskListRow, TaskSummary, TaskView, sort_oldest_first};

use crate::{
    Error, IdentityConfig, Session, TaskRelations,
    diagnostics::DivergenceWarning,
    rules,
    search::Query,
    write::{AuthorId, Change, TaskEdit, TaskPlan},
};

#[derive(Debug, Clone)]
pub enum Assignee {
    Name(String),
    Unassign,
}

pub enum MoveTo<'a> {
    Project(&'a ProjectKey),
    Parent(&'a TaskRef),
}

#[derive(Debug, Default)]
pub struct TaskFilter<'a> {
    pub project: Option<&'a ProjectKey>,
    pub status: Option<&'a TaskStatus>,
    pub parent: Option<&'a TaskRef>,
    pub search: Option<&'a Query>,
}

impl<C: IdentityConfig> Session<C> {
    pub fn task_create(
        &mut self,
        project: &ProjectKey,
        parent: Option<&TaskRef>,
        draft: Draft,
        relations: TaskRelations,
    ) -> Result<TaskSummary, Error> {
        self.write_task(
            NewOrigin::Command,
            "Create task",
            |board, schema, author| {
                let (project, _) = board.project_by_key(project)?;
                let parent = parent
                    .map(|reference| {
                        let id = board.resolve_task(reference)?;
                        let row = board.require_task(id)?;
                        let project = board
                            .task_project(row.parent)?
                            .ok_or(trail_task::Error::ParentProject)?;
                        Ok::<_, Error>(Parent {
                            id,
                            project,
                            is_subtask: board.parent_type(row.parent) == Some(EntityType::Task),
                        })
                    })
                    .transpose()?;
                let create = draft.clone().create(schema, project, parent, author()?)?;
                Ok(TaskPlan::Write(Change::Create(
                    create,
                    relations.plan(board, schema, None)?.unwrap_or_default(),
                )))
            },
            |after, task, author| after.task_summary(task, author),
        )
    }

    pub fn task_update(
        &mut self,
        task: &TaskRef,
        changes: Changes<Assignee>,
        relations: TaskRelations,
    ) -> Result<TaskSummary, Error> {
        self.task_edit(task, "Update task", relations, |board, _| {
            let Changes {
                title,
                status,
                priority,
                assignee,
                body,
            } = changes.clone();
            let assignee = assignee
                .map(|choice| resolve_assignee(choice, board))
                .transpose()?;
            Ok(Edit::Update(Changes {
                title,
                status,
                priority,
                assignee,
                body,
            }))
        })
    }

    pub fn task_pickup(&mut self, task: &TaskRef) -> Result<TaskSummary, Error> {
        self.task_edit(
            task,
            "Pick up task",
            TaskRelations::default(),
            |_, author| Ok(Edit::Pickup(author()?)),
        )
    }

    pub fn task_complete(
        &mut self,
        task: &TaskRef,
        resolution: TaskResolution,
    ) -> Result<TaskSummary, Error> {
        self.task_edit(task, "Complete task", TaskRelations::default(), |_, _| {
            Ok(Edit::Complete(resolution.clone()))
        })
    }

    pub fn task_reopen(&mut self, task: &TaskRef) -> Result<TaskSummary, Error> {
        self.task_edit(task, "Reopen task", TaskRelations::default(), |_, _| {
            Ok(Edit::Reopen)
        })
    }

    pub fn task_move(&mut self, task: &TaskRef, to: MoveTo<'_>) -> Result<TaskSummary, Error> {
        self.write_task(
            NewOrigin::Command,
            "Move task",
            |board, schema, _| {
                let id = board.resolve_task(task)?;
                let row = board.require_task(id)?;
                let destination = match to {
                    MoveTo::Project(key) => Destination::Project(board.project_by_key(key)?.0),
                    MoveTo::Parent(task) => Destination::Task(board.resolve_task(task)?),
                };
                if destination.id() == row.parent
                    && !row
                        .conflicts
                        .iter()
                        .any(|conflict| conflict.targets(&Part::Parent))
                {
                    let task = board.task_from_row(id, row)?;
                    return Ok(TaskPlan::Unchanged(
                        board.proposed_task_summary(&task, None)?,
                    ));
                }
                let edit = TaskEdit {
                    id,
                    conflicts: row.conflicts,
                    assignments: Vec::new(),
                };
                Ok(TaskPlan::Write(plan_move(
                    board,
                    schema,
                    edit,
                    destination,
                )?))
            },
            |after, task, author| after.task_summary(task, author),
        )
    }

    fn task_edit(
        &mut self,
        task: &TaskRef,
        message: &'static str,
        relations: TaskRelations,
        mut edit: impl FnMut(&PinnedBoard<'_>, &mut AuthorId<'_>) -> Result<Edit, Error>,
    ) -> Result<TaskSummary, Error> {
        self.write_task(
            NewOrigin::Command,
            message,
            |board, schema, author| {
                let id = board.resolve_task(task)?;
                let task = board.require_task(id)?;
                let edit = edit(board, author)?;
                let mut assignments = edit.plan(schema, &task.status, task.resolution.as_ref())?;
                let relations = relations.plan(board, schema, Some(&task))?;
                if assignments.is_empty() && relations.is_none() {
                    return Err(Error::EmptyUpdate);
                }
                assignments.extend(relations.unwrap_or_default());
                if assignments.is_empty() {
                    let task = board.task_from_row(id, task)?;
                    return Ok(TaskPlan::Unchanged(
                        board.proposed_task_summary(&task, None)?,
                    ));
                }
                Ok(TaskPlan::Write(Change::Edit(
                    TaskEdit {
                        id,
                        conflicts: task.conflicts,
                        assignments,
                    },
                    Vec::new(),
                )))
            },
            |after, task, author| after.task_summary(task, author),
        )
    }

    pub fn task_history(&self, task: &TaskRef) -> Result<Vec<trail_history::Change>, Error> {
        self.read_board(|board| trail_history::history(board, task, &self.schema))
    }

    pub fn task_show(&self, task: &TaskRef) -> Result<TaskView, Error> {
        self.read_board(|board| board.task_view(task))
    }

    pub fn task_list(&self, filter: TaskFilter<'_>) -> Result<Vec<TaskSummary>, Error> {
        let TaskFilter {
            project,
            status,
            parent,
            search,
        } = filter;
        let Scanned { rows, divergent } = if let Some(query) = search {
            let scanned =
                self.read_board(|board| board.selected_task_views(project, status, parent))?;
            Scanned {
                rows: query.select(scanned.rows)?,
                divergent: scanned.divergent,
            }
        } else {
            let mut scanned =
                self.read_board(|board| board.task_summaries(project, status, parent))?;
            sort_oldest_first(&mut scanned.rows, |task| (task.created_at, &task.key));
            scanned
        };
        self.warn_hidden_divergence(
            divergent,
            rows.iter().filter(|task| task.divergent.is_some()).count(),
        );
        Ok(rows)
    }

    pub fn task_list_rows(&self, filter: TaskFilter<'_>) -> Result<Vec<TaskListRow>, Error> {
        if filter.search.is_some() {
            return Ok(self
                .task_list(filter)?
                .into_iter()
                .map(TaskListRow::from)
                .collect());
        }
        let scanned = self.read_board(|board| {
            board.task_list_rows(filter.project, filter.status, filter.parent)
        })?;
        self.warn_hidden_divergence(
            scanned.divergent,
            scanned.rows.iter().filter(|task| task.divergent).count(),
        );
        Ok(scanned.rows)
    }

    fn warn_hidden_divergence(&self, scanned: usize, shown: usize) {
        if let Some(count) = std::num::NonZeroUsize::new(scanned.saturating_sub(shown)) {
            self.diagnostics.warn(&DivergenceWarning::Filtered(count));
        }
    }
}

pub(crate) fn plan_move(
    board: &PinnedBoard<'_>,
    schema: &Schema,
    mut edit: TaskEdit,
    destination: Destination,
) -> Result<Change, Error> {
    let mut carried = Vec::new();
    for id in rules::move_targets(schema, board, edit.id, destination)? {
        let assignment = Assignment::Parent(destination.id());
        if id == edit.id {
            edit.assignments.push(assignment);
        } else {
            carried.push(TaskEdit {
                id,
                conflicts: board.require_task(id)?.conflicts,
                assignments: vec![assignment],
            });
        }
    }
    Ok(Change::Edit(edit, carried))
}

fn resolve_assignee(choice: Assignee, board: &PinnedBoard<'_>) -> Result<EntityId, Error> {
    let Assignee::Name(name) = choice else {
        return Ok(UNASSIGNED);
    };
    Ok(board.identities()?.names().resolve(&name)?)
}
