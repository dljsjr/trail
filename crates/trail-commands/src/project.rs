use std::collections::BTreeSet;

use trail_cache::ProjectRow;
use trail_entity::{Project, Read};
use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_keys::{ProjectKey, ProjectRef};
use trail_one_line::OneLine;
use trail_op::EntityType;
use trail_payload::{Assignment, ConflictPart, FieldName, Payload};
use trail_schema::fields;
use trail_store::NewOrigin;
use trail_views::{PinnedBoard, ProjectListRow, ProjectView};

use crate::{
    Error, IdentityConfig, Session,
    write::{Plan, append_create, assignment_operation},
};

impl<C: IdentityConfig> Session<C> {
    pub fn project_create(&mut self, draft: trail_project::Draft) -> Result<ProjectView, Error> {
        let key = draft.key().clone();
        let create = draft.create();
        self.write_project("Create project", |board, stage| {
            require_free_key(board, &key, None)?;
            let (staging, author, ts) = stage.input()?;
            let id = append_create(
                staging,
                EntityType::Project,
                create.clone(),
                NewOrigin::Command(author),
                ts,
            )?;
            Ok(Plan::Write(id))
        })
    }

    pub fn project_update(
        &mut self,
        project: &ProjectRef,
        new_key: Option<ProjectKey>,
        name: Option<OneLine>,
    ) -> Result<ProjectView, Error> {
        self.write_project("Update project", |board, stage| {
            let (id, row) = project_for_update(board, project)?;
            let history = stage.project_history(&self.schema, id)?;
            let key_edit = new_key.as_ref().and_then(|key| {
                field_update(&history, fields::KEY, row.key.as_str(), key.as_str())
            });
            if let (Some(_), Some(key)) = (&key_edit, &new_key) {
                require_free_key(board, key, Some(id))?;
            }
            let name_edit = name.as_ref().and_then(|name| {
                field_update(&history, fields::NAME, row.name.as_str(), name.as_str())
            });
            if key_edit.is_none() && name_edit.is_none() {
                return Ok(Plan::Unchanged(ProjectView::from_row(
                    id,
                    &row,
                    history.entity.body,
                )));
            }
            let (staging, author, ts) = stage.input()?;
            let ops = key_edit
                .into_iter()
                .chain(name_edit)
                .map(|(assignment, resolves)| {
                    assignment_operation(assignment, resolves, NewOrigin::Command(author), ts)
                })
                .collect::<Result<_, _>>()?;
            staging.append(EntityType::Project, Some(id), ops)?;
            Ok(Plan::Write(id))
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

fn project_for_update(
    board: &PinnedBoard<'_>,
    project: &ProjectRef,
) -> Result<(EntityId, ProjectRow), Error> {
    match project {
        ProjectRef::Id(id) => Ok((
            *id,
            board.project(*id)?.ok_or(Error::ProjectIdNotFound(*id))?,
        )),
        ProjectRef::Key(key) => match board.project_by_key(key) {
            Err(trail_views::Error::AmbiguousProject(key)) => {
                let mut candidates: Vec<_> = board
                    .projects_by_key()?
                    .into_iter()
                    .filter_map(|(id, row)| (row.key == key).then_some(id))
                    .collect();
                candidates.sort_unstable();
                Err(Error::AmbiguousProjectUpdate { key, candidates })
            }
            result => Ok(result?),
        },
    }
}

fn require_free_key(
    board: &PinnedBoard<'_>,
    key: &ProjectKey,
    owner: Option<EntityId>,
) -> Result<(), Error> {
    match board.project_by_key(key) {
        Ok((id, _)) if Some(id) == owner => Ok(()),
        Ok(_) | Err(trail_views::Error::AmbiguousProject(_)) => {
            Err(Error::DuplicateProject(key.clone()))
        }
        Err(trail_views::Error::ProjectNotFound(_)) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn field_update(
    history: &Read<Project>,
    field: FieldName,
    before: &str,
    after: &str,
) -> Option<(Assignment, BTreeSet<OpId>)> {
    let part = ConflictPart::Field(field.clone());
    let resolves: BTreeSet<_> = history
        .log
        .log()
        .open_conflicts()
        .filter_map(|open| match open.entry().payload() {
            Payload::Conflict(conflict) if conflict.part == part => Some(open.display.id),
            _ => None,
        })
        .collect();
    (before != after || !resolves.is_empty()).then(|| {
        (
            Assignment::Field {
                field,
                value: Value::String(after.to_owned()),
            },
            resolves,
        )
    })
}
