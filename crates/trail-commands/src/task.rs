use std::collections::BTreeSet;

use trail_id::EntityId;
use trail_identity_labels::Unresolved;
use trail_keys::{DisplayKeys, ProjectKey, TaskRef};
use trail_op::EntityType;
use trail_schema::{TaskResolution, TaskStatus, UNASSIGNED};
use trail_task::{Changes, Draft, Edit, Parent};
use trail_views::{Label, State, StoreView, TaskView};

use crate::{
    Error, IdentityConfig, ReadCheck, Session, TaskFiles, TaskRelations,
    project::resolve_project,
    search::Query,
    write::{AuthorId, Change, Command},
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

impl<C: IdentityConfig, R: TaskFiles> Session<C, R> {
    pub fn task_create(
        &mut self,
        project: &ProjectKey,
        parent: Option<&TaskRef>,
        draft: Draft,
        relations: TaskRelations,
    ) -> Result<TaskView, Error> {
        let (id, view) = self.write(|state, schema, author| {
            let project = resolve_project(state, project)?;
            let parent = parent
                .map(|reference| {
                    let id = resolve_task(state, reference)?;
                    let task = &state.task(id).ok_or(Error::Unlisted(id))?.entity;
                    Ok::<_, Error>(Parent {
                        id,
                        project: task.placement.project,
                        kind: &task.placement.kind,
                    })
                })
                .transpose()?;
            let create = draft.create(schema, project, parent, author()?)?;
            Ok(Command {
                ty: EntityType::Task,
                change: Change::Create(
                    create,
                    relations.plan(state, schema, None)?.unwrap_or_default(),
                ),
                message: "Create task",
            })
        })?;
        take_task(view, id)
    }

    pub fn task_update(
        &mut self,
        task: &TaskRef,
        changes: Changes<Assignee>,
        relations: TaskRelations,
    ) -> Result<TaskView, Error> {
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

    pub fn task_pickup(&mut self, task: &TaskRef) -> Result<TaskView, Error> {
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
    ) -> Result<TaskView, Error> {
        self.task_edit(task, "Complete task", TaskRelations::default(), |_, _| {
            Ok(Edit::Complete(resolution))
        })
    }

    pub fn task_reopen(&mut self, task: &TaskRef) -> Result<TaskView, Error> {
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
    ) -> Result<TaskView, Error> {
        let (id, view) = self.write(|state, schema, author| {
            let id = resolve_task(state, task)?;
            let read = state.task(id).ok_or(Error::Unlisted(id))?;
            let edit = edit(state, author)?;
            let task = &read.entity;
            let mut assignments = edit.plan(schema, &task.status, task.resolution.as_ref())?;
            let relations = relations.plan(state, schema, Some(task))?;
            if assignments.is_empty() && relations.is_none() {
                return Err(Error::EmptyUpdate);
            }
            assignments.extend(relations.unwrap_or_default());
            Ok(Command {
                ty: EntityType::Task,
                change: Change::Edit(read.into(), assignments),
                message,
            })
        })?;
        take_task(view, id)
    }

    fn resolve_read_task(&self, task: &TaskRef) -> Result<(State, EntityId), Error> {
        let state = State::read(&self.store, &self.schema)?;
        let id = resolve_task(&state, task)?;
        Ok((state, id))
    }

    pub fn task_history(&mut self, task: &TaskRef) -> Result<Vec<trail_history::Change>, Error> {
        let (state, id) = self.resolve_read_task(task)?;
        let state = self.read(Some(&BTreeSet::from([id])), Some(state))?;
        let task = state.task(id).ok_or(Error::Unlisted(id))?;
        Ok(trail_history::history(&state, task)?)
    }

    pub fn task_show(&mut self, task: &TaskRef) -> Result<TaskView, Error> {
        let shown = trail_views::show(&self.store, &self.schema, task, |warning| {
            self.diagnostics.warn(warning);
        })?;
        let id = shown.view.id;
        let mut scope = BTreeSet::from([id]);
        scope.extend(
            shown
                .view
                .rule_conflicts
                .iter()
                .flat_map(|rule| rule.participants()),
        );
        if matches!(self.check_task_files(Some(&scope))?, ReadCheck::Unchanged) {
            return Ok(shown.view);
        }
        let state = self.lock()?.state;
        if state.tip() == shown.tip {
            Ok(shown.view)
        } else {
            take_task(state.view(&self.schema)?, id)
        }
    }

    pub fn task_list(&mut self, filter: TaskFilter<'_>) -> Result<Vec<TaskView>, Error> {
        let state = self.read(None, None)?;
        let parent = filter
            .parent
            .map(|reference| resolve_task(&state, reference))
            .transpose()?;
        let mut tasks = state.view(&self.schema)?.tasks;
        tasks.retain(|task| {
            filter
                .project
                .is_none_or(|key| state.project_key(task.project.id) == Some(key))
                && filter.status.is_none_or(|wanted| task.status == *wanted)
                && parent.is_none_or(|id| task.parent.as_ref().is_some_and(|label| label.id == id))
        });
        if let Some(query) = filter.search {
            return query.select(tasks);
        }
        sort_oldest_first(&mut tasks);
        Ok(tasks)
    }
}

pub(crate) fn sort_oldest_first(tasks: &mut [TaskView]) {
    tasks.sort_by(|a, b| (a.created_at, &a.key).cmp(&(b.created_at, &b.key)));
}

fn resolve_assignee(choice: Assignee, state: &State) -> Result<EntityId, Error> {
    let Assignee::Name(name) = choice else {
        return Ok(UNASSIGNED);
    };
    let names = state.identity_names();
    match names.resolve(&name) {
        Ok(id) => Ok(id),
        Err(Unresolved::UnknownId(id)) => Err(Error::IdentityNotFound(id)),
        Err(Unresolved::Unknown) => Err(Error::UnknownIdentity(name)),
        Err(Unresolved::Ambiguous(ids)) => Err(Error::AmbiguousIdentity {
            name,
            candidates: ids
                .into_iter()
                .map(|id| Label {
                    id,
                    name: names.label(id),
                })
                .collect(),
        }),
    }
}

pub(crate) fn resolve_task(state: &State, reference: &TaskRef) -> Result<EntityId, Error> {
    Ok(DisplayKeys::new(&state.key_entries()?).resolve_task(reference)?)
}

pub(crate) fn take_task(view: StoreView, id: EntityId) -> Result<TaskView, Error> {
    view.tasks
        .into_iter()
        .find(|task| task.id == id)
        .ok_or(Error::Unlisted(id))
}
