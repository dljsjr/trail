use trail_id::EntityId;
use trail_keys::{DisplayKeys, ProjectKey, TaskRef};
use trail_schema::{TaskResolution, TaskStatus, UNASSIGNED};
use trail_task::{Changes, Draft, Edit, Parent};
use trail_views::{State, TaskSummary, TaskView};

use crate::{
    Error, IdentityConfig, Session, TaskRelations,
    project::resolve_project,
    search::Query,
    write::{AuthorId, Change, TaskCommand, TaskPlan},
};

#[derive(Debug)]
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
        self.write_task(|state, schema, author| {
            let project = resolve_project(state.project_state(), project)?.entity.id;
            let parent = parent
                .map(|reference| {
                    let task = &state.select_task(reference)?.read().entity;
                    Ok::<_, Error>(Parent {
                        id: task.id,
                        project: task.placement.project,
                        kind: &task.placement.kind,
                    })
                })
                .transpose()?;
            let create = draft.create(schema, project, parent, author()?)?;
            Ok(TaskPlan::Write(TaskCommand {
                change: Change::Create(
                    create,
                    relations.plan(state, schema, None)?.unwrap_or_default(),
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
        self.task_edit(task, "Update task", relations, |state, _| {
            let Changes {
                title,
                status,
                priority,
                assignee,
                body,
            } = changes;
            let assignee = assignee
                .map(|choice| resolve_assignee(choice, state))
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
            Ok(Edit::Complete(resolution))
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
        edit: impl FnOnce(&State, &mut AuthorId<'_>) -> Result<Edit, Error>,
    ) -> Result<TaskSummary, Error> {
        self.write_task(|state, schema, author| {
            let read = state.select_task(task)?.read();
            let edit = edit(state, author)?;
            let task = &read.entity;
            let mut assignments = edit.plan(schema, &task.status, task.resolution.as_ref())?;
            let relations = relations.plan(state, schema, Some(task))?;
            if assignments.is_empty() && relations.is_none() {
                return Err(Error::EmptyUpdate);
            }
            assignments.extend(relations.unwrap_or_default());
            if assignments.is_empty() {
                return Ok(TaskPlan::Unchanged(task));
            }
            Ok(TaskPlan::Write(TaskCommand {
                change: Change::Edit(read.into(), assignments),
                message,
            }))
        })
    }

    pub fn task_history(&self, task: &TaskRef) -> Result<Vec<trail_history::Change>, Error> {
        let state = State::read(&self.store, &self.schema)?;
        let selected = state.select_task(task)?;
        Ok(trail_history::history(&state, selected.read()))
    }

    pub fn task_show(&self, task: &TaskRef) -> Result<TaskView, Error> {
        Ok(trail_views::show(
            &self.store,
            &self.schema,
            task,
            |warning| {
                self.diagnostics.warn(warning);
            },
        )?)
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

fn resolve_assignee(choice: Assignee, state: &State) -> Result<EntityId, Error> {
    let Assignee::Name(name) = choice else {
        return Ok(UNASSIGNED);
    };
    Ok(state.identity_names().resolve(&name)?)
}

pub(crate) fn resolve_task(state: &State, reference: &TaskRef) -> Result<EntityId, Error> {
    Ok(DisplayKeys::new(&state.key_entries()).resolve_task(reference)?)
}
