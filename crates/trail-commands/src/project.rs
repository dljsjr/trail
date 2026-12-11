use trail_keys::ProjectKey;
use trail_views::{ProjectListRow, ProjectView};

use crate::{Error, IdentityConfig, Session};

impl<C: IdentityConfig> Session<C> {
    pub fn project_create(&mut self, draft: trail_project::Draft) -> Result<ProjectView, Error> {
        let key = draft.key().clone();
        let create = draft.create();
        self.write_project(|board| match board.project_by_key(&key) {
            Ok(_) | Err(trail_views::Error::AmbiguousProject(_)) => {
                Err(Error::DuplicateProject(key.clone()))
            }
            Err(trail_views::Error::ProjectNotFound(_)) => Ok(create.clone()),
            Err(error) => Err(error.into()),
        })
    }

    pub fn project_list(&self) -> Result<Vec<ProjectView>, Error> {
        self.read_board(|board| {
            board
                .projects_by_key()?
                .iter()
                .map(|(id, row)| board.project_view_from_row(*id, row))
                .collect()
        })
    }

    pub fn project_list_rows(&self) -> Result<Vec<ProjectListRow>, Error> {
        self.read_board(|board| {
            Ok(board
                .projects_by_key()?
                .into_iter()
                .map(|(_, row)| row.into())
                .collect())
        })
    }

    pub fn project_show(&self, key: &ProjectKey) -> Result<ProjectView, Error> {
        self.read_board(|board| {
            let (id, row) = board.project_by_key(key)?;
            board.project_view_from_row(id, &row)
        })
    }
}
