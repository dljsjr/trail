use std::{borrow::Cow, iter};

use trail_citation::{TextForm, store};
use trail_jcs::Value;
use trail_payload::Assignment;
use trail_schema::fields;
use trail_views::PinnedBoard;

use crate::{Error, write::Change};

impl Change {
    pub(crate) fn store_citations(&mut self, board: &PinnedBoard<'_>) -> Result<(), Error> {
        match self {
            Self::Create(create, assignments) => {
                if let Some(Value::String(title)) = create.fields.get_mut(&fields::TITLE) {
                    store_text(board, TextForm::Inline, title)?;
                }
                store_text(board, TextForm::Block, &mut create.body)?;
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
            Assignment::Body(body) => store_text(board, TextForm::Block, body)?,
            Assignment::Field {
                field,
                value: Value::String(title),
            } if *field == fields::TITLE => store_text(board, TextForm::Inline, title)?,
            _ => {}
        }
    }
    Ok(())
}

fn store_text(board: &PinnedBoard<'_>, form: TextForm, text: &mut String) -> Result<(), Error> {
    if let Cow::Owned(cited) = store(form, text, |reference| board.mention_task(reference))? {
        *text = cited;
    }
    Ok(())
}
