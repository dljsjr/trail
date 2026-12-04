use trail_id::EntityId;
use trail_identity_labels::Unresolved;
use trail_jcs::Value;
use trail_keys::{DisplayKeys, ProjectKey, TaskRef};
use trail_op::EntityType;
use trail_payload::Assignment;
use trail_schema::{TaskResolution, TaskStatus, UNASSIGNED, fields};
use trail_task::{Changes, Draft, Edit};

use crate::{
    Error, IdentityConfig, Label, Session, StoreView, TaskFiles, TaskView,
    project::resolve_project,
    state::{Entity, State},
    write::{Change, Command},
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
}

impl<C: IdentityConfig, R: TaskFiles> Session<C, R> {
    pub fn task_create(
        &mut self,
        project: &ProjectKey,
        parent: Option<&TaskRef>,
        draft: Draft,
    ) -> Result<TaskView, Error> {
        let (id, view) = self.write(|state, schema, author| {
            let project = resolve_project(state, project)?;
            let parent = parent
                .map(|reference| {
                    let id = resolve_task(state, reference)?;
                    let placement = state.tasks[&id]
                        .projection
                        .placement
                        .as_ref()
                        .ok_or(Error::ParentPlacement(id))?;
                    Ok::<_, Error>((id, placement))
                })
                .transpose()?;
            let create = draft.create(schema, project, parent, author)?;
            Ok(Command {
                ty: EntityType::Task,
                change: Change::Create(create),
                message: "Create task",
            })
        })?;
        Ok(take_task(view, id))
    }

    pub fn task_update(
        &mut self,
        task: &TaskRef,
        changes: Changes<Assignee>,
    ) -> Result<TaskView, Error> {
        self.task_edit(task, "Update task", |state, _| {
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
        self.task_edit(task, "Pick up task", |_, author| Ok(Edit::Pickup(author)))
    }

    pub fn task_complete(
        &mut self,
        task: &TaskRef,
        resolution: TaskResolution,
    ) -> Result<TaskView, Error> {
        self.task_edit(task, "Complete task", |_, _| Ok(Edit::Complete(resolution)))
    }

    pub fn task_reopen(&mut self, task: &TaskRef) -> Result<TaskView, Error> {
        self.task_edit(task, "Reopen task", |_, _| Ok(Edit::Reopen))
    }

    fn task_edit(
        &mut self,
        task: &TaskRef,
        message: &'static str,
        edit: impl FnOnce(&State, EntityId) -> Result<Edit, Error>,
    ) -> Result<TaskView, Error> {
        let (id, view) = self.write(|state, schema, author| {
            let id = resolve_task(state, task)?;
            let task = state
                .tasks
                .get(&id)
                .ok_or_else(|| trail_keys::ResolveError::NotFound(task.as_str().to_owned()))?;
            let edit = edit(state, author)?;
            task_command(task, edit.plan(schema, &task.projection.fields)?, message)
        })?;
        Ok(take_task(view, id))
    }

    pub(crate) fn read_task(&mut self, task: &TaskRef) -> Result<(State, EntityId), Error> {
        let state = State::read(&self.store, &self.schema)?;
        let id = resolve_task(&state, task)?;
        Ok((self.read(Some(id), Some(state))?, id))
    }

    pub fn task_show(&mut self, task: &TaskRef) -> Result<TaskView, Error> {
        let (state, id) = self.read_task(task)?;
        Ok(take_task(state.view(), id))
    }

    pub fn task_list(&mut self, filter: TaskFilter<'_>) -> Result<Vec<TaskView>, Error> {
        let state = self.read(None, None)?;
        let parent = filter
            .parent
            .map(|reference| resolve_task(&state, reference))
            .transpose()?;
        let mut tasks = state.view().tasks;
        tasks.retain(|task| {
            filter.project.is_none_or(|key| {
                task.project
                    .as_ref()
                    .and_then(|project| state.project_keys.get(&project.id))
                    == Some(key)
            }) && filter.status.is_none_or(|wanted| {
                task.fields
                    .get(&fields::STATUS)
                    .and_then(Value::as_str)
                    .and_then(|word| self.schema.stored_task_status(word))
                    == Some(wanted)
            }) && parent.is_none_or(|id| task.parent.as_ref().is_some_and(|label| label.id == id))
        });
        tasks.sort_by(|a, b| (a.created_at, &a.key).cmp(&(b.created_at, &b.key)));
        Ok(tasks)
    }
}

fn resolve_assignee(choice: Assignee, state: &State) -> Result<EntityId, Error> {
    let Assignee::Name(name) = choice else {
        return Ok(UNASSIGNED);
    };
    let names = state.identity_names();
    match names.resolve(&name) {
        Ok(id) if id == UNASSIGNED || state.identities.contains_key(&id) => Ok(id),
        Ok(id) => Err(Error::IdentityNotFound(id)),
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
    Ok(DisplayKeys::new(&state.key_entries(), state.min_key_length()).resolve_task(reference)?)
}

fn take_task(view: StoreView, id: EntityId) -> TaskView {
    view.tasks
        .into_iter()
        .find(|task| task.id == id)
        .expect("resolved task is in the view")
}

fn task_command<'a>(
    previous: &'a Entity,
    assignments: Vec<Assignment>,
    message: &'static str,
) -> Result<Command<'a>, Error> {
    if assignments.is_empty() {
        return Err(Error::EmptyUpdate);
    }
    Ok(Command {
        ty: EntityType::Task,
        change: Change::Edit(previous, assignments),
        message,
    })
}
