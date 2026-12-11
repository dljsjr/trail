use std::{borrow::Cow, iter};

use trail_citation::{store, task_form};
use trail_jcs::Value;
use trail_payload::{Assignment, Part};
use trail_views::PinnedBoard;

use crate::{Error, write::Change};

impl Change {
    pub(crate) fn store_citations(&mut self, board: &PinnedBoard<'_>) -> Result<(), Error> {
        match self {
            Self::Create(create, assignments) => {
                for (name, value) in &mut create.fields {
                    if let Value::String(text) = value {
                        store_text(board, &Part::Field(name.clone()), text)?;
                    }
                }
                store_text(board, &Part::Body, &mut create.body)?;
                store_assignments(board, assignments)
            }
            Self::Edit(primary, carried) => {
                for edit in iter::once(primary).chain(carried) {
                    store_assignments(board, &mut edit.assignments)?;
                }
                Ok(())
            }
        }
    }
}

fn store_assignments(board: &PinnedBoard<'_>, assignments: &mut [Assignment]) -> Result<(), Error> {
    for assignment in assignments {
        match assignment {
            Assignment::Body(body) => store_text(board, &Part::Body, body)?,
            Assignment::Field {
                field,
                value: Value::String(text),
            } => store_text(board, &Part::Field(field.clone()), text)?,
            _ => {}
        }
    }
    Ok(())
}

fn store_text(board: &PinnedBoard<'_>, part: &Part, text: &mut String) -> Result<(), Error> {
    if let Some(form) = task_form(part)
        && let Cow::Owned(cited) = store(form, text, |reference| board.mention_task(reference))?
    {
        *text = cited;
    }
    Ok(())
}
