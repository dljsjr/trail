use trail_entity::{Project, Read};
use trail_keys::ProjectKey;
use trail_op::EntityType;
use trail_store::NewOrigin;
use trail_views::{ProjectView, State};

use crate::{
    Error, IdentityConfig, Session, now,
    write::{Author, stage_create},
};

impl<C: IdentityConfig> Session<C> {
    pub fn project_create(&mut self, draft: trail_project::Draft) -> Result<ProjectView, Error> {
        self.with_write(|writer, mut txn, state| {
            let ts = now()?;
            if state.projects().any(|read| read.entity.key == *draft.key()) {
                return Err(Error::DuplicateProject(draft.key().clone()));
            }
            let schema = writer.schema;
            let author = Author::load(writer.config, schema, state, txn.staging(), ts)?;
            let history = stage_create(
                txn.staging(),
                schema,
                EntityType::Project,
                draft.create(),
                NewOrigin::Command(author.id),
                ts,
            )?;
            let project = Project::from_log(schema, history.log())?;
            writer.commit(
                txn,
                &author,
                ts,
                "Create project",
                ProjectView::from(&project),
            )
        })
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
