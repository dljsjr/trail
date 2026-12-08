use std::collections::BTreeMap;

use trail_entity::Task;
use trail_file_format::ParsedFile;
use trail_hand_edits::{CompareError, Written};
use trail_id::EntityId;
use trail_identity_labels::Identities;
use trail_keys::{DisplayKeys, TaskKeyEntry, TaskRef};
use trail_op::EntityType;
use trail_payload::Assignment;
use trail_recovery::Recover;
use trail_schema::{Schema, TaskResolution, TaskStatus};
use trail_store::NewOrigin;
use trail_views::{ConflictView, State, TaskView};

use crate::{
    Error, IdentityConfig, Session, now, rules,
    task::{resolve_task, take_task},
    write::{Author, Change},
};

#[derive(Debug, thiserror::Error)]
pub enum FileRefusal {
    #[error("The file isn't UTF-8 text")]
    Encoding(#[from] std::str::Utf8Error),
    #[error(transparent)]
    Format(#[from] trail_file_format::Error),
    #[error(transparent)]
    Edit(#[from] trail_hand_edits::EditRefusal),
    #[error(transparent)]
    Rule(#[from] crate::RuleRefusal),
    #[error("Trail doesn't have a record of what this file showed before the edit")]
    MissingBase,
    #[error("The file's task or project no longer exists")]
    MissingTarget,
    #[error("The file changed while Trail was writing it")]
    LateEdit,
}

pub struct MdDraft {
    id: EntityId,
    document: Markdown,
    base: State,
}

impl MdDraft {
    pub fn text(&self) -> &str {
        &self.document.text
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

impl<C: IdentityConfig, R> Session<C, R> {
    pub fn md_documents(&self) -> Result<Vec<ExportDocument>, Error> {
        let state = State::read(&self.store, &self.schema)?;
        state
            .view(&self.schema)?
            .tasks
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
        Ok(self.md_draft(task)?.document.text)
    }

    pub fn md_draft(&self, task: &TaskRef) -> Result<MdDraft, Error> {
        let base = State::read(&self.store, &self.schema)?;
        let id = resolve_task(&base, task)?;
        let document = render(&base, &self.schema, id)?;
        Ok(MdDraft { id, document, base })
    }

    pub fn md_apply(&mut self, draft: MdDraft, edited: &[u8]) -> Result<(), Error> {
        if draft.text().as_bytes() == edited {
            return Ok(());
        }
        let schema = &self.schema;
        let lock = self
            .store
            .lock(|message| self.diagnostics.progress(message))?;
        let mut txn = lock.txn()?;
        let state = State::read_snapshot(txn.staging().snapshot(), schema)?;
        let read = state.task(draft.id).ok_or(FileRefusal::MissingTarget)?;
        let current = render(&state, schema, draft.id)?;
        let edited = draft.document.parse(edited, schema)?;
        let base_names = ComparisonNames::new(&draft.base)?;
        let tip_names = ComparisonNames::new(&state)?;
        let base = base_names.written(draft.document.read_back(draft.id, schema)?);
        let tip = tip_names.written(current.read_back(draft.id, schema)?);
        let assignments = compare_assignments(draft.id, &edited, &base, &tip, schema)??;
        if assignments.is_empty() {
            return Ok(());
        }
        let assignments = with_implied_clear(
            schema,
            &read.entity.status,
            read.entity.resolution.as_ref(),
            assignments,
        )??;
        let ts = now()?;
        let author = Author::load(&self.clone_config, schema, &state, txn.staging(), ts)?;
        let log = Change::Edit(read.into(), assignments).stage(
            txn.staging(),
            schema,
            EntityType::Task,
            NewOrigin::ManualEdit(author.id),
            ts,
        )?;
        let staged = BTreeMap::from([(draft.id, Task::from_log(schema, &log)?)]);
        if let Some((_, refusal)) = rules::introduced(schema, &state, &staged)?
            .into_iter()
            .next()
        {
            return Err(refusal.into());
        }
        author.commit(
            txn,
            &self.clone_config,
            self.observer.as_mut(),
            ts,
            "Edit task Markdown",
        )?;
        Ok(())
    }
}

struct Markdown {
    text: String,
    body_in_conflict: bool,
}

impl Markdown {
    fn parse(&self, bytes: &[u8], schema: &Schema) -> Result<ParsedFile, FileRefusal> {
        let text = std::str::from_utf8(bytes)?;
        Ok(trail_file_format::parse_task(
            text,
            schema,
            self.body_in_conflict,
        )?)
    }

    fn read_back(&self, task: EntityId, schema: &Schema) -> Result<ParsedFile, Error> {
        trail_file_format::parse_task(&self.text, schema, self.body_in_conflict)
            .map_err(|source| Error::ReadMarkdown { task, source })
    }
}

fn render(state: &State, schema: &Schema, id: EntityId) -> Result<Markdown, Error> {
    let view = take_task(state.view(schema)?, id)?;
    Ok(Markdown {
        body_in_conflict: view
            .conflicts
            .iter()
            .any(|block| matches!(block, ConflictView::Body(_))),
        text: task_markdown(&view)?,
    })
}

pub(crate) fn task_markdown(view: &TaskView) -> Result<String, Error> {
    trail_views::task_markdown(view).map_err(|source| Error::WriteMarkdown {
        key: view.key.clone(),
        source,
    })
}

pub(crate) struct ComparisonNames<'a> {
    task_keys: Vec<TaskKeyEntry<'a>>,
    identities: Identities<'a>,
}

impl<'a> ComparisonNames<'a> {
    pub(crate) fn new(state: &'a State) -> Result<Self, trail_views::Error> {
        Ok(Self {
            task_keys: state.key_entries()?,
            identities: state.identity_names(),
        })
    }

    pub(crate) fn written(&self, file: ParsedFile) -> Written<'_> {
        Written {
            file,
            tasks: DisplayKeys::new(&self.task_keys),
            identities: &self.identities,
        }
    }
}

pub(crate) fn compare_assignments(
    entity: EntityId,
    edited: &ParsedFile,
    base: &Written<'_>,
    tip: &Written<'_>,
    schema: &Schema,
) -> Result<Result<Vec<Assignment>, FileRefusal>, Error> {
    match trail_hand_edits::compare(edited, base, tip, schema) {
        Ok(assignments) => Ok(Ok(assignments)),
        Err(CompareError::Refused(reason)) => Ok(Err(reason.into())),
        Err(CompareError::WrittenIdentity(source)) => Err(Error::WrittenIdentity {
            task: entity,
            source,
        }),
    }
}

pub(crate) fn with_implied_clear(
    schema: &Schema,
    status: &TaskStatus,
    resolution: Option<&TaskResolution>,
    mut assignments: Vec<Assignment>,
) -> Result<Result<Vec<Assignment>, FileRefusal>, Error> {
    match trail_task::plan_resolution_change(schema, status, resolution, &assignments) {
        Ok(clear) => {
            if let Some(clear) = clear {
                assignments.insert(0, clear);
            }
            Ok(Ok(assignments))
        }
        Err(error) if error.recovery().is_some() => Err(error.into()),
        Err(error) => Ok(Err(trail_hand_edits::EditRefusal::from(error).into())),
    }
}

#[cfg(test)]
mod tests {
    use trail_id::OpId;
    use trail_identity_labels::IdentityNames;
    use trail_jcs::Value;
    use trail_recovery::Recovery;
    use trail_schema::fields;

    use super::*;

    #[test]
    fn a_status_assignment_trail_cant_read_is_a_bug_not_a_refusal() {
        let schema = Schema::format_1();
        let assignments = vec![Assignment::Field {
            field: fields::STATUS,
            value: Value::String("done".into()),
        }];

        let error =
            with_implied_clear(&schema, schema.initial_status(), None, assignments).unwrap_err();

        assert_eq!(error.recovery(), Some(Recovery::Bug));
    }

    #[test]
    fn a_written_identity_that_does_not_resolve_is_a_bug_not_a_refusal() {
        let schema = Schema::format_1();
        let parse = |reporter| {
            trail_file_format::parse_task(
                &format!("---\nreporter: {reporter}\n---\n"),
                &schema,
                false,
            )
            .unwrap()
        };
        let names = ComparisonNames {
            task_keys: Vec::new(),
            identities: Identities::new(vec![IdentityNames {
                id: OpId::of(b"known reporter").into(),
                name: Some("Known"),
                aliases: Vec::new(),
            }]),
        };
        let id = OpId::of(b"task").into();
        let written = names.written(parse("Not written by a valid writer"));
        let edited = parse("Known");

        let error = compare_assignments(id, &edited, &written, &written, &schema).unwrap_err();

        assert!(matches!(error, Error::WrittenIdentity { task, .. } if task == id));
        assert_eq!(error.recovery(), Some(Recovery::Bug));
    }
}
