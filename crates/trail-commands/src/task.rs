use trail_id::EntityId;
use trail_keys::{DisplayKeys, ProjectKey, TaskRef};
use trail_schema::{TaskResolution, TaskStatus, UNASSIGNED};
use trail_task::{Changes, Draft, Edit, Parent};
use trail_views::{PinnedBoard, State, TaskSummary, TaskView};

use crate::{
    Error, IdentityConfig, Session, TaskRelations,
    search::Query,
    write::{AuthorId, Change, TaskCommand, TaskPlan},
};

#[derive(Debug, Clone)]
pub enum Assignee {
    Name(String),
    Unassign,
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
        self.write_task(|board, schema, author| {
            let project = board.project_id(project)?;
            let parent = parent
                .map(|reference| {
                    let id = board.resolve_task(reference)?;
                    let row = board.task(id)?.ok_or(Error::Unlisted(id))?;
                    Ok::<_, Error>((id, row))
                })
                .transpose()?;
            let parent = parent.as_ref().map(|(id, row)| Parent {
                id: *id,
                project: row.placement.project,
                kind: &row.placement.kind,
            });
            let create = draft.clone().create(schema, project, parent, author()?)?;
            Ok(TaskPlan::Write(TaskCommand {
                change: Change::Create(
                    create,
                    relations.plan(board, schema, None)?.unwrap_or_default(),
                ),
                message: "Create task",
            }))
        })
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

    fn task_edit(
        &mut self,
        task: &TaskRef,
        message: &'static str,
        relations: TaskRelations,
        mut edit: impl FnMut(&PinnedBoard<'_, '_>, &mut AuthorId<'_>) -> Result<Edit, Error>,
    ) -> Result<TaskSummary, Error> {
        self.write_task(|board, schema, author| {
            let id = board.resolve_task(task)?;
            let task = board.task(id)?.ok_or(Error::Unlisted(id))?;
            let edit = edit(board, author)?;
            let mut assignments = edit.plan(schema, &task.status, task.resolution.as_ref())?;
            let relations = relations.plan(board, schema, Some(&task))?;
            if assignments.is_empty() && relations.is_none() {
                return Err(Error::EmptyUpdate);
            }
            assignments.extend(relations.unwrap_or_default());
            if assignments.is_empty() {
                let body = board
                    .body(id)?
                    .ok_or(trail_views::Error::from(trail_cache::Doubt))?;
                return Ok(TaskPlan::Unchanged(Box::new(task.into_task(id, body))));
            }
            Ok(TaskPlan::Write(TaskCommand {
                change: Change::Edit(id, task.conflicts, assignments),
                message,
            }))
        })
    }

    pub fn task_history(&self, task: &TaskRef) -> Result<Vec<trail_history::Change>, Error> {
        self.read_board(|board| trail_history::history(board, &self.schema, task))
    }

    pub fn task_show(&self, task: &TaskRef) -> Result<TaskView, Error> {
        self.read_board(|board| board.task_view(&self.schema, task))
    }

    pub fn task_list(&self, filter: TaskFilter<'_>) -> Result<Vec<TaskSummary>, Error> {
        let state = State::read(&self.store, &self.schema)?;
        let parent = filter
            .parent
            .map(|reference| resolve_task(&state, reference))
            .transpose()?;
        let include = |task: &trail_entity::Task, project: Option<&ProjectKey>| {
            filter.project.is_none_or(|key| Some(key) == project)
                && filter.status.is_none_or(|wanted| task.status == *wanted)
                && parent.is_none_or(|id| task.placement.parent == Some(id))
        };
        if let Some(query) = filter.search {
            return query.select(state.task_views(&self.schema, include)?);
        }
        let mut tasks = state.task_summaries(include)?;
        sort_oldest_first(&mut tasks);
        Ok(tasks)
    }
}

pub(crate) fn sort_oldest_first(tasks: &mut [TaskSummary]) {
    tasks.sort_by(|a, b| (a.created_at, &a.key).cmp(&(b.created_at, &b.key)));
}

fn resolve_assignee(choice: Assignee, board: &PinnedBoard<'_, '_>) -> Result<EntityId, Error> {
    let Assignee::Name(name) = choice else {
        return Ok(UNASSIGNED);
    };
    Ok(board.identities()?.names().resolve(&name)?)
}

pub(crate) fn resolve_task(state: &State, reference: &TaskRef) -> Result<EntityId, Error> {
    Ok(DisplayKeys::new(&state.key_entries()).resolve_task(reference)?)
}
