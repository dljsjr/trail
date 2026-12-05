use std::collections::BTreeSet;

use trail_id::EntityId;
use trail_keys::ProjectKey;

use trail_views::{ProjectView, State, StoreView};

use crate::{Error, IdentityConfig, Session, TaskFiles, write};

impl<C: IdentityConfig, R: TaskFiles> Session<C, R> {
    pub fn project_create(&mut self, draft: trail_project::Draft) -> Result<ProjectView, Error> {
        let (id, view) = self.write(|state, _, _| {
            if state.projects().any(|read| read.entity.key == *draft.key()) {
                return Err(Error::DuplicateProject(draft.key().clone()));
            }
            Ok(write::Command {
                ty: trail_op::EntityType::Project,
                change: write::Change::Create(draft.create(), Vec::new()),
                message: "Create project",
            })
        })?;
        take_project(view, id)
    }

    pub fn project_list(&mut self) -> Result<Vec<ProjectView>, Error> {
        let mut projects = self.read(None, None)?.view(&self.schema)?.projects;
        projects.sort_by(|a, b| a.key.as_str().cmp(b.key.as_str()));
        Ok(projects)
    }

    pub fn project_show(&mut self, key: &ProjectKey) -> Result<ProjectView, Error> {
        let state = State::read(&self.store, &self.schema)?;
        let id = resolve_project(&state, key)?;
        let state = self.read(Some(&BTreeSet::from([id])), Some(state))?;
        take_project(state.view(&self.schema)?, id)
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
        .projects()
        .filter_map(|read| (read.entity.key == *key).then_some(read.entity.id));
    let id = matches
        .next()
        .ok_or_else(|| Error::ProjectNotFound(key.clone()))?;
    if matches.next().is_some() {
        return Err(Error::AmbiguousProject(key.clone()));
    }
    Ok(id)
}
