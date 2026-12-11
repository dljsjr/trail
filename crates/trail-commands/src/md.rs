use trail_id::EntityId;
use trail_keys::{ProjectRef, TaskRef};
use trail_md_edit::EditRefusal;
use trail_store::NewOrigin;
use trail_task_md::{Markdown, TaskFile};
use trail_views::{TaskView, task_document};

use crate::{
    Error, IdentityConfig, Session,
    task::plan_move,
    write::{Change, TaskEdit, TaskPlan},
};

#[derive(Debug, thiserror::Error)]
pub enum FileRefusal {
    #[error("The file isn't UTF-8 text")]
    Encoding(#[from] std::str::Utf8Error),
    #[error(transparent)]
    Format(#[from] trail_task_md::Error),
    #[error(transparent)]
    Edit(#[from] EditRefusal),
    #[error("The task no longer exists")]
    MissingTarget,
}

impl From<EditRefusal> for Error {
    fn from(value: EditRefusal) -> Self {
        FileRefusal::from(value).into()
    }
}

pub struct MdDraft {
    id: EntityId,
    markdown: Markdown,
    base: TaskFile,
}

impl MdDraft {
    pub fn text(&self) -> &str {
        &self.markdown.text
    }
}

pub struct ExportDocument {
    filename: String,
    text: String,
}

impl ExportDocument {
    pub fn filename(&self) -> &str {
        &self.filename
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

impl<C> Session<C> {
    pub fn md_documents(&self) -> Result<Vec<ExportDocument>, Error> {
        self.read_board(|board| board.all_task_views())?
            .into_iter()
            .map(|task| {
                Ok(ExportDocument {
                    filename: format!("{}.md", task.summary.key),
                    text: task_markdown(&task)?,
                })
            })
            .collect()
    }

    pub fn md_show(&self, task: &TaskRef) -> Result<String, Error> {
        let view = self.read_board(|board| board.task_view(task))?;
        task_markdown(&view)
    }

    pub fn md_draft(&self, task: &TaskRef) -> Result<MdDraft, Error> {
        let view = self.read_board(|board| board.task_view(task))?;
        let (base, markdown) = task_document(&view).map_err(|source| Error::WriteMarkdown {
            key: view.summary.key,
            source,
        })?;
        Ok(MdDraft {
            id: view.summary.id,
            markdown,
            base,
        })
    }
}

impl<C: IdentityConfig> Session<C> {
    pub fn md_apply(&mut self, draft: MdDraft, edited: &[u8]) -> Result<(), Error> {
        if draft.text().as_bytes() == edited {
            return Ok(());
        }
        let edited = std::str::from_utf8(edited).map_err(FileRefusal::from)?;
        let edited = trail_task_md::parse_task(edited, &self.schema, draft.markdown.body_width)
            .map_err(FileRefusal::from)?;
        self.write_task(
            NewOrigin::ManualEdit,
            "Edit task Markdown",
            |board, schema, _| {
                let row = board.task(draft.id)?.ok_or(FileRefusal::MissingTarget)?;
                let task = board.task_from_row(draft.id, row)?;
                let roster = board.identities()?;
                let names = roster.names();
                let tip = board.edit_file(&task, &names)?;
                let changes = trail_md_edit::compare(
                    &edited,
                    &draft.base,
                    &tip,
                    |reference| {
                        board.resolve_task(reference).map_err(|error| match error {
                            trail_views::Error::Resolve(error) => EditRefusal::from(error).into(),
                            other => Error::from(other),
                        })
                    },
                    |reference| match reference.reference() {
                        ProjectRef::Key(key) => Ok(board.project_by_key(key)?.0),
                        ProjectRef::Id(id) => board
                            .project(*id)?
                            .map(|_| *id)
                            .ok_or(Error::ProjectIdNotFound(*id)),
                    },
                    &names,
                    schema,
                )?;
                if changes.is_empty() {
                    return Ok(TaskPlan::Unchanged(()));
                }
                let destination = changes.destination();
                let assignments =
                    changes.assignments(schema, &task.status, task.resolution.as_ref())?;
                let edit = TaskEdit {
                    id: task.id,
                    conflicts: task.conflicts,
                    assignments,
                };
                let change = match destination {
                    Some(destination) => plan_move(board, schema, edit, destination)?,
                    None => Change::Edit(edit, Vec::new()),
                };
                Ok(TaskPlan::Write(change))
            },
            |_, _, _| Ok(()),
        )
    }
}

pub(crate) fn task_markdown(view: &TaskView) -> Result<String, Error> {
    trail_views::task_markdown(view).map_err(|source| Error::WriteMarkdown {
        key: view.summary.key.clone(),
        source,
    })
}
