use trail_id::EntityId;
use trail_identity_labels::Identities;
use trail_keys::{DisplayKeys, TaskKeyEntry, TaskRef};
use trail_md_edit::{CompareError, Written};
use trail_op::EntityType;
use trail_payload::Assignment;
use trail_recovery::Recover;
use trail_schema::{Schema, TaskResolution, TaskStatus};
use trail_store::NewOrigin;
use trail_task_md::{Markdown, ParsedFile};
use trail_views::{State, TaskView};

use crate::{
    Error, IdentityConfig, Session, now,
    task::{resolve_task, take_task},
    write::{Author, Change, TaskCommand},
};

#[derive(Debug, thiserror::Error)]
pub enum FileRefusal {
    #[error("The file isn't UTF-8 text")]
    Encoding(#[from] std::str::Utf8Error),
    #[error(transparent)]
    Format(#[from] trail_task_md::Error),
    #[error(transparent)]
    Edit(#[from] trail_md_edit::EditRefusal),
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

impl<C> Session<C> {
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
}

impl<C: IdentityConfig> Session<C> {
    pub fn md_apply(&mut self, draft: MdDraft, edited: &[u8]) -> Result<(), Error> {
        if draft.text().as_bytes() == edited {
            return Ok(());
        }
        self.with_write(|writer, mut txn, state| {
            let schema = writer.schema;
            let read = state.task(draft.id).ok_or(FileRefusal::MissingTarget)?;
            let current = render(state, schema, draft.id)?;
            let edited = parse_edited(&draft.document, edited, schema)?;
            let base_names = ComparisonNames::new(&draft.base)?;
            let tip_names = ComparisonNames::new(state)?;
            let base = base_names.written(read_back(&draft.document, draft.id, schema)?);
            let tip = tip_names.written(read_back(&current, draft.id, schema)?);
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

fn parse_edited(
    document: &Markdown,
    bytes: &[u8],
    schema: &Schema,
) -> Result<ParsedFile, FileRefusal> {
    let text = std::str::from_utf8(bytes)?;
    Ok(trail_task_md::parse_task(
        text,
        schema,
        document.body_width,
    )?)
}

fn read_back(document: &Markdown, task: EntityId, schema: &Schema) -> Result<ParsedFile, Error> {
    trail_task_md::parse_task(&document.text, schema, document.body_width)
        .map_err(|source| Error::ReadMarkdown { task, source })
}

fn render(state: &State, schema: &Schema, id: EntityId) -> Result<Markdown, Error> {
    let view = take_task(state.view(schema)?, id)?;
    trail_views::render_task(&view).map_err(|source| Error::WriteMarkdown {
        key: view.key,
        source,
    })
}

pub(crate) fn task_markdown(view: &TaskView) -> Result<String, Error> {
    trail_views::task_markdown(view).map_err(|source| Error::WriteMarkdown {
        key: view.key.clone(),
        source,
    })
}

struct ComparisonNames<'a> {
    task_keys: Vec<TaskKeyEntry<'a>>,
    identities: Identities<'a>,
}

impl<'a> ComparisonNames<'a> {
    fn new(state: &'a State) -> Result<Self, trail_views::Error> {
        Ok(Self {
            task_keys: state.key_entries()?,
            identities: state.identity_names(),
        })
    }

    fn written(&self, file: ParsedFile) -> Written<'_> {
        Written {
            file,
            tasks: DisplayKeys::new(&self.task_keys),
            identities: &self.identities,
        }
    }
}

fn compare_assignments(
    entity: EntityId,
    edited: &ParsedFile,
    base: &Written<'_>,
    tip: &Written<'_>,
    schema: &Schema,
) -> Result<Result<Vec<Assignment>, FileRefusal>, Error> {
    match trail_md_edit::compare(edited, base, tip, schema) {
        Ok(assignments) => Ok(Ok(assignments)),
        Err(CompareError::Refused(reason)) => Ok(Err(reason.into())),
        Err(CompareError::WrittenIdentity(source)) => Err(Error::WrittenIdentity {
            task: entity,
            source,
        }),
    }
}

fn with_implied_clear(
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
        Err(error) => Ok(Err(trail_md_edit::EditRefusal::from(error).into())),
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
            trail_task_md::parse_task(&format!("---\nreporter: {reporter}\n---\n"), &schema, None)
                .unwrap()
        };
        let names = ComparisonNames {
            task_keys: Vec::new(),
            identities: [(
                OpId::of(b"known reporter").into(),
                IdentityNames {
                    name: "Known",
                    aliases: Vec::new(),
                },
            )]
            .into_iter()
            .collect(),
        };
        let id = OpId::of(b"task").into();
        let written = names.written(parse("Not written by a valid writer"));
        let edited = parse("Known");

        let error = compare_assignments(id, &edited, &written, &written, &schema).unwrap_err();

        assert!(matches!(error, Error::WrittenIdentity { task, .. } if task == id));
        assert_eq!(error.recovery(), Some(Recovery::Bug));
    }
}
