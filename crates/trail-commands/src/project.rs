use trail_id::EntityId;
use trail_keys::ProjectKey;

use crate::{Error, IdentityConfig, ProjectView, Session, TaskFiles, state::State, write};

impl<C: IdentityConfig, R: TaskFiles> Session<C, R> {
    pub fn project_create(&mut self, draft: trail_project::Draft) -> Result<ProjectView, Error> {
        let (id, view) = self.write(|state, _, _| {
            if state.project_keys.values().any(|key| key == draft.key()) {
                return Err(Error::DuplicateProject(draft.key().clone()));
            }
            Ok(write::Command {
                ty: trail_op::EntityType::Project,
                change: write::Change::Create(draft.create()),
                message: "Create project",
            })
        })?;
        Ok(view
            .projects
            .into_iter()
            .find(|project| project.id == id)
            .expect("new project is in the view"))
    }

    pub fn project_list(&mut self) -> Result<Vec<ProjectView>, Error> {
        let mut projects = self.read(None, None)?.view(&self.schema).projects;
        projects.sort_by(|a, b| {
            a.key
                .as_ref()
                .map(ProjectKey::as_str)
                .cmp(&b.key.as_ref().map(ProjectKey::as_str))
        });
        Ok(projects)
    }

    pub fn project_show(&mut self, key: &ProjectKey) -> Result<ProjectView, Error> {
        let state = State::read(&self.store, &self.schema)?;
        let id = resolve_project(&state, key)?;
        let state = self.read(Some(id), Some(state))?;
        Ok(state
            .view(&self.schema)
            .projects
            .into_iter()
            .find(|project| project.id == id)
            .expect("resolved project is in the view"))
    }
}

pub(crate) fn resolve_project(state: &State, key: &ProjectKey) -> Result<EntityId, Error> {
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
