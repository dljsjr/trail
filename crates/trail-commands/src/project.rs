use trail_id::EntityId;
use trail_keys::ProjectKey;

use crate::{
    Error, IdentityConfig, ProjectView, Session, StoreView, TaskFiles, state::State, write,
};

impl<C: IdentityConfig, R: TaskFiles> Session<C, R> {
    pub fn project_create(&mut self, draft: trail_project::Draft) -> Result<ProjectView, Error> {
        let (id, view) = self.write(|state, _, _| {
            if state
                .projects
                .values()
                .any(|read| read.entity.key == *draft.key())
            {
                return Err(Error::DuplicateProject(draft.key().clone()));
            }
            Ok(write::Command {
                ty: trail_op::EntityType::Project,
                change: write::Change::Create(draft.create()),
                message: "Create project",
            })
        })?;
        take_project(view, id)
    }

    pub fn project_list(&mut self) -> Result<Vec<ProjectView>, Error> {
        let mut projects = self.read(None, None)?.view()?.projects;
        projects.sort_by(|a, b| a.key.as_str().cmp(b.key.as_str()));
        Ok(projects)
    }

    pub fn project_show(&mut self, key: &ProjectKey) -> Result<ProjectView, Error> {
        let state = State::read(&self.store, &self.schema)?;
        let id = resolve_project(&state, key)?;
        let state = self.read(Some(id), Some(state))?;
        take_project(state.view()?, id)
    }
}

fn take_project(view: StoreView, id: EntityId) -> Result<ProjectView, Error> {
    view.projects
        .into_iter()
        .find(|project| project.id == id)
        .ok_or(Error::Unlisted(id))
}

pub(crate) fn resolve_project(state: &State, key: &ProjectKey) -> Result<EntityId, Error> {
    let mut matches = state
        .projects
        .iter()
        .filter_map(|(&id, read)| (read.entity.key == *key).then_some(id));
    let id = matches
        .next()
        .ok_or_else(|| Error::ProjectNotFound(key.clone()))?;
    if matches.next().is_some() {
        return Err(Error::AmbiguousProject(key.clone()));
    }
    Ok(id)
}
