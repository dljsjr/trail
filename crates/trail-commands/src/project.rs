use trail_jcs::Value;
use trail_keys::ProjectKey;
use trail_one_line::OneLine;
use trail_payload::Assignment;
use trail_schema::fields;
use trail_views::{PinnedBoard, ProjectListRow, ProjectView};

use crate::{Error, IdentityConfig, Session, write::ProjectChange};

impl<C: IdentityConfig> Session<C> {
    pub fn project_create(&mut self, draft: trail_project::Draft) -> Result<ProjectView, Error> {
        let key = draft.key().clone();
        let create = draft.create();
        self.write_project("Create project", |board| {
            require_free_key(board, &key)?;
            Ok(ProjectChange::Create(create.clone()))
        })
    }

    pub fn project_update(
        &mut self,
        project: &ProjectKey,
        new_key: Option<ProjectKey>,
        name: Option<OneLine>,
    ) -> Result<ProjectView, Error> {
        self.write_project("Update project", |board| {
            let (id, previous) = board.project_by_key(project)?;
            if let Some(key) = &new_key
                && key != &previous.key
            {
                require_free_key(board, key)?;
            }
            let assignments: Vec<_> = [
                (fields::KEY, new_key.as_ref().map(ToString::to_string)),
                (
                    fields::NAME,
                    name.as_ref().map(|name| name.as_str().to_owned()),
                ),
            ]
            .into_iter()
            .filter_map(|(field, value)| {
                Some(Assignment::Field {
                    field,
                    value: Value::String(value?),
                })
            })
            .collect();
            if assignments.is_empty() {
                return Err(Error::EmptyUpdate);
            }
            Ok(ProjectChange::Edit(id, assignments))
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

fn require_free_key(board: &PinnedBoard<'_>, key: &ProjectKey) -> Result<(), Error> {
    match board.project_by_key(key) {
        Ok(_) | Err(trail_views::Error::AmbiguousProject(_)) => {
            Err(Error::DuplicateProject(key.clone()))
        }
        Err(trail_views::Error::ProjectNotFound(_)) => Ok(()),
        Err(error) => Err(error.into()),
    }
}
