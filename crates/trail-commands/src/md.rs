use trail_id::EntityId;
use trail_identity_labels::Identities;
use trail_keys::{DisplayKeys, ProjectKey, TaskKeyEntry, TaskKeyRow, TaskRef};
use trail_md_edit::{EditRefusal, Written};
use trail_op::EntityType;
use trail_store::NewOrigin;
use trail_task_md::{Markdown, TaskFile};
use trail_views::{State, TaskView, task_file};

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
    #[error("The draft refers to {article} {kind} that no longer exists", article = article(.0), kind = .0.as_str())]
    StaleReference(EntityType),
}

fn article(kind: &EntityType) -> &'static str {
    match kind {
        EntityType::Identity => "an",
        EntityType::Project | EntityType::Task => "a",
    }
}

pub struct MdDraft {
    id: EntityId,
    markdown: Markdown,
    base: TaskFile,
    keys: Vec<StartingKey>,
    identities: Identities<'static>,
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
                    filename: format!("{}.md", task.key),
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
        let (view, names) = state.select_task(task)?.view_and_names(&self.schema)?;
        let base = task_file(&view);
        let markdown = base.render().map_err(|source| Error::WriteMarkdown {
            key: view.key,
            source,
        })?;
        let keys = names.keys.into_iter().map(StartingKey::from).collect();
        Ok(MdDraft {
            id: view.id,
            markdown,
            base,
            keys,
            identities: names.identities.into_owned(),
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
            let (view, names) = row.view_and_names(schema)?;
            let base = Written {
                file: draft.base,
                tasks: DisplayKeys::new(&draft.keys),
            };
            let tip = Written {
                file: task_file(&view),
                tasks: DisplayKeys::new(&names.keys),
            };
            let changes = trail_md_edit::compare(&edited, &base, &tip, &draft.identities, schema)
                .map_err(FileRefusal::from)?;
            if changes.is_empty() {
                return Ok(());
            }
            let assignments = changes
                .assignments(schema, &read.entity.status, read.entity.resolution.as_ref())
                .map_err(FileRefusal::from)?;
            let ts = now()?;
            let author = Author::load(writer.config, schema, state, txn.staging(), ts)?;
            let origin = NewOrigin::ManualEdit(author.id);
            let command = TaskCommand {
                change: Change::Edit(read.into(), assignments),
                message: "Edit task Markdown",
            };
            writer
                .commit_task(txn, state, command, &author, origin, ts)
                .map_err(|error| match error {
                    Error::StagedLog {
                        source: trail_schema::LogError::MissingReference { kind, .. },
                        ..
                    } => FileRefusal::StaleReference(kind).into(),
                    error => error,
                })?;
            Ok(())
        })
    }
}

pub(crate) fn task_markdown(view: &TaskView) -> Result<String, Error> {
    trail_views::task_markdown(view).map_err(|source| Error::WriteMarkdown {
        key: view.key.clone(),
        source,
    })
}

struct StartingKey {
    id: EntityId,
    project: ProjectKey,
    legacy_keys: Vec<String>,
}

impl From<TaskKeyEntry<'_>> for StartingKey {
    fn from(entry: TaskKeyEntry<'_>) -> Self {
        Self {
            id: entry.id,
            project: entry.project_key.clone(),
            legacy_keys: entry.legacy_keys.to_vec(),
        }
    }
}

impl TaskKeyRow for StartingKey {
    fn key_entry(&self) -> TaskKeyEntry<'_> {
        TaskKeyEntry {
            id: self.id,
            project_key: &self.project,
            legacy_keys: &self.legacy_keys,
        }
    }
}
