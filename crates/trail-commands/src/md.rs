use trail_id::EntityId;
use trail_keys::{DisplayKeys, TaskRef};
use trail_md_edit::EditRefusal;
use trail_store::NewOrigin;
use trail_task_md::{Markdown, TaskFile};
use trail_views::{State, TaskView, task_document};

use crate::{
    Error, IdentityConfig, Session, now,
    write::{Author, Change, TaskCommand},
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
        let state = State::read(&self.store, &self.schema)?;
        state
            .task_views(&self.schema, |_, _| true)?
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
        let state = State::read(&self.store, &self.schema)?;
        task_markdown(&state.select_task(task)?.view(&self.schema)?)
    }

    pub fn md_draft(&self, task: &TaskRef) -> Result<MdDraft, Error> {
        let state = State::read(&self.store, &self.schema)?;
        let view = state.select_task(task)?.view(&self.schema)?;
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
        self.with_write(|writer, mut txn, state| {
            let schema = writer.schema;
            let row = state
                .task_row(draft.id)?
                .ok_or(FileRefusal::MissingTarget)?;
            let read = row.read();
            let entries = state.key_entries()?;
            let keys = DisplayKeys::new(&entries);
            let identities = state.identity_names();
            let tip = row.edit_file(&entries, &identities);
            let changes = trail_md_edit::compare(
                &edited,
                &draft.base,
                &tip,
                |reference| keys.resolve_task(reference),
                &identities,
                schema,
            )
            .map_err(FileRefusal::from)?;
            if changes.is_empty() {
                return Ok(());
            }
            let assignments = changes
                .assignments(schema, &read.entity.status, read.entity.resolution.as_ref())
                .map_err(FileRefusal::from)?;
            let ts = now()?;
            let author = Author::load(
                writer.config,
                schema,
                state.project_state(),
                txn.staging(),
                ts,
            )?;
            let origin = NewOrigin::ManualEdit(author.id);
            let command = TaskCommand {
                change: Change::Edit(read.into(), assignments),
                message: "Edit task Markdown",
            };
            writer.commit_task(txn, state, command, &author, origin, ts)?;
            Ok(())
        })
    }
}

pub(crate) fn task_markdown(view: &TaskView) -> Result<String, Error> {
    trail_views::task_markdown(view).map_err(|source| Error::WriteMarkdown {
        key: view.summary.key.clone(),
        source,
    })
}
