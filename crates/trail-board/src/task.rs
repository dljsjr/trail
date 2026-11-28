use trail_backend::Backend;
use trail_id::EntityId;
use trail_jcs::Value;
use trail_keys::{BoardKeys, ProjectKey, TaskRef};
use trail_op::{EntityType, OpKind};
use trail_task::{Changes, Draft, Edit, Patch};
use trail_vocab::{TaskResolution, TaskStatus};

use crate::{
    Board, BoardRenderer, BoardView, Error, IdentityConfig, TaskView, state::State, write::Command,
};

#[derive(Debug, Default)]
pub struct TaskFilter<'a> {
    pub project: Option<&'a ProjectKey>,
    pub status: Option<&'a TaskStatus>,
    pub parent: Option<&'a TaskRef>,
}

impl<B: Backend, C: IdentityConfig, R: BoardRenderer> Board<B, C, R> {
    pub fn task_create(
        &mut self,
        project: &ProjectKey,
        parent: Option<&TaskRef>,
        draft: Draft,
    ) -> Result<TaskView, Error> {
        let (id, view) = self.write(|state, vocabulary, author| {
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
            let create = draft.create(vocabulary, project, parent, author)?;
            Ok(Command::create(EntityType::Task, create, "Create task")?)
        })?;
        Ok(take_task(view, id))
    }

    pub fn task_update(&mut self, task: &TaskRef, changes: Changes) -> Result<TaskView, Error> {
        self.task_edit(task, "Update task", |_| Edit::Update(changes))
    }

    pub fn task_pickup(&mut self, task: &TaskRef) -> Result<TaskView, Error> {
        self.task_edit(task, "Pick up task", Edit::Pickup)
    }

    pub fn task_complete(
        &mut self,
        task: &TaskRef,
        resolution: TaskResolution,
    ) -> Result<TaskView, Error> {
        self.task_edit(task, "Complete task", |_| Edit::Complete(resolution))
    }

    pub fn task_reopen(&mut self, task: &TaskRef) -> Result<TaskView, Error> {
        self.task_edit(task, "Reopen task", |_| Edit::Reopen)
    }

    fn task_edit(
        &mut self,
        task: &TaskRef,
        message: &'static str,
        edit: impl FnOnce(EntityId) -> Edit,
    ) -> Result<TaskView, Error> {
        let (id, view) = self.write(|state, vocabulary, author| {
            let id = resolve_task(state, task)?;
            let task = state.writable_task(id)?;
            let edit = edit(author);
            if let Edit::Update(changes) = &edit
                && let Some(Some(assignee)) = changes.assignee
                && !state.identities.contains_key(&assignee)
            {
                return Err(Error::IdentityNotFound(assignee));
            }
            task_command(
                &task.log,
                edit.plan(vocabulary, &task.projection.fields)?,
                message,
            )
        })?;
        Ok(take_task(view, id))
    }

    pub fn task_show(&mut self, task: &TaskRef) -> Result<TaskView, Error> {
        let state = self.read()?;
        let id = resolve_task(&state, task)?;
        Ok(take_task(state.view(), id))
    }

    pub fn task_list(&mut self, filter: TaskFilter<'_>) -> Result<Vec<TaskView>, Error> {
        let state = self.read()?;
        let parent = filter
            .parent
            .map(|reference| resolve_task(&state, reference))
            .transpose()?;
        let status = "status".parse().expect("status is a valid field name");
        Ok(state.view().tasks.into_iter().filter(|task| {
            filter.project.is_none_or(|key| task.project.as_ref().and_then(|project| state.project_keys.get(&project.id)) == Some(key))
                && filter.status.is_none_or(|wanted| matches!(task.fields.get(&status), Some(Value::String(value)) if value == wanted.as_str()))
                && parent.is_none_or(|id| task.parent.as_ref().is_some_and(|label| label.id == id))
        }).collect())
    }

    fn read(&mut self) -> Result<State, Error> {
        self.renderer.before_read().map_err(Error::CheckRender)?;
        State::read(&self.store)
    }
}

fn resolve_project(state: &State, key: &ProjectKey) -> Result<EntityId, Error> {
    let mut matches = state
        .project_keys
        .iter()
        .filter_map(|(&id, candidate)| (candidate == key).then_some(id));
    let id = matches
        .next()
        .ok_or_else(|| Error::ProjectNotFound(key.clone()))?;
    if matches.next().is_some() {
        return Err(Error::AmbiguousProject(key.clone()));
    }
    Ok(id)
}

fn resolve_task(state: &State, reference: &TaskRef) -> Result<EntityId, Error> {
    Ok(BoardKeys::new(&state.key_entries(), state.min_key_length()).resolve_task(reference)?)
}

fn take_task(view: BoardView, id: EntityId) -> TaskView {
    view.tasks
        .into_iter()
        .find(|task| task.id == id)
        .expect("resolved task is in the view")
}

fn task_command<'a>(
    previous: &'a trail_log::Log,
    patch: Patch,
    message: &'static str,
) -> Result<Command<'a>, Error> {
    let mut ops = patch
        .fields
        .into_iter()
        .map(|(field, value)| {
            Ok((
                OpKind::SetField,
                trail_payload::encode_set_field(field, value)?,
            ))
        })
        .collect::<Result<Vec<_>, trail_op::Error>>()?;
    if let Some(body) = patch.body {
        ops.push((OpKind::SetBody, trail_payload::encode_set_body(body)?));
    }
    if ops.is_empty() {
        return Err(Error::EmptyUpdate);
    }
    Ok(Command {
        ty: EntityType::Task,
        previous: Some(previous),
        ops,
        message,
    })
}
