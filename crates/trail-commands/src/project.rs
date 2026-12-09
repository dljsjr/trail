use trail_entity::{Project, Read};
use trail_id::EntityId;
use trail_keys::ProjectKey;

use trail_views::{ProjectView, State, StoreView};

use crate::{Error, IdentityConfig, Session, write};

impl<C: IdentityConfig> Session<C> {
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

    pub fn project_list(&self) -> Result<Vec<ProjectView>, Error> {
        let state = State::read(&self.store, &self.schema)?;
        let mut projects: Vec<_> = state
            .projects()
            .map(|read| ProjectView::from(&read.entity))
            .collect();
        projects.sort_by(|a, b| a.key.as_str().cmp(b.key.as_str()));
        Ok(projects)
    }

    pub fn project_show(&self, key: &ProjectKey) -> Result<ProjectView, Error> {
        let state = State::read(&self.store, &self.schema)?;
        let project = resolve_project(&state, key)?;
        Ok(ProjectView::from(&project.entity))
    }
}

fn take_project(view: StoreView, id: EntityId) -> Result<ProjectView, Error> {
    view.projects
        .into_iter()
        .find(|project| project.id == id)
        .ok_or(Error::Unlisted(id))
}

pub(crate) fn resolve_project<'a>(
    state: &'a State,
    key: &ProjectKey,
) -> Result<&'a Read<Project>, Error> {
    let mut matches = state.projects().filter(|read| read.entity.key == *key);
    let project = matches
        .next()
        .ok_or_else(|| Error::ProjectNotFound(key.clone()))?;
    if matches.next().is_some() {
        return Err(Error::AmbiguousProject(key.clone()));
    }
    Ok(project)
}
