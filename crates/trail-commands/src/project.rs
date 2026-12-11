use trail_cache::RowData;
use trail_entity::{Project, Read};
use trail_keys::ProjectKey;
use trail_op::EntityType;
use trail_store::NewOrigin;
use trail_views::{ProjectState, ProjectView};

use crate::{
    Error, IdentityConfig, Session, now,
    write::{Author, PlannedWrite, append_create, prepare},
};

impl<C: IdentityConfig> Session<C> {
    pub fn project_create(&mut self, draft: trail_project::Draft) -> Result<ProjectView, Error> {
        let key = draft.key().clone();
        let create = draft.create();
        self.with_writer(|writer, mut lock| {
            writer.with_board(&mut lock, |board, lock| {
                match board.project_id(&key) {
                    Ok(_) | Err(trail_views::Error::AmbiguousProject(_)) => {
                        return Err(Error::DuplicateProject(key.clone()));
                    }
                    Err(trail_views::Error::ProjectNotFound(_)) => (),
                    Err(error) => return Err(error.into()),
                }
                let ts = now()?;
                let mut txn = lock.txn_at(board.tip())?;
                let author = Author::load_with(
                    writer.config,
                    |id| Ok(board.identity(id)?),
                    txn.staging(),
                    ts,
                )?;
                let id = append_create(
                    txn.staging(),
                    EntityType::Project,
                    create.clone(),
                    NewOrigin::Command(author.id),
                    ts,
                )?;
                let (prepared, hints) = prepare(txn, board, writer.schema)?;
                let view = hints
                    .iter()
                    .find_map(|projection| {
                        let row = projection.row();
                        let RowData::Project(project) = &row.data else {
                            return None;
                        };
                        (row.id == id).then_some(())?;
                        Some(ProjectView::from_row(
                            id,
                            project,
                            projection.body()?.to_owned(),
                        ))
                    })
                    .ok_or(Error::Unlisted(id))?;
                Ok(PlannedWrite {
                    prepared,
                    result: view,
                    hints,
                    author,
                    ts,
                    message: "Create project",
                })
            })
        })
    }

    pub fn project_list(&self) -> Result<Vec<ProjectView>, Error> {
        let state = ProjectState::read(&self.store, &self.schema)?;
        let mut projects: Vec<_> = state
            .projects()
            .map(|read| ProjectView::from(&read.entity))
            .collect();
        projects.sort_by(|a, b| a.key.as_str().cmp(b.key.as_str()));
        Ok(projects)
    }

    pub fn project_show(&self, key: &ProjectKey) -> Result<ProjectView, Error> {
        let state = ProjectState::read(&self.store, &self.schema)?;
        let project = resolve_project(&state, key)?;
        Ok(ProjectView::from(&project.entity))
    }
}

pub(crate) fn resolve_project<'a>(
    state: &'a ProjectState,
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
