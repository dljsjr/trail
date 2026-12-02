use trail_jcs::Value;
use trail_page::Page;
use trail_payload::{Assignment, FieldName};
use trail_task::Title;
use trail_text::OneLine;
use trail_vocab::{UnknownValue, Vocabulary};

use crate::{PageKind, value_at};

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum FieldError {
    #[error("The value must be text or `null`")]
    NotText,
    #[error("The value {0}")]
    Vocabulary(#[from] UnknownValue),
    #[error("The title {0}")]
    Title(#[from] trail_task::Error),
    #[error("The value {0}")]
    Line(#[from] trail_text::Multiline),
}

pub(crate) fn normalize(
    kind: PageKind,
    field: &FieldName,
    value: &Value,
    vocabulary: &Vocabulary,
) -> Result<Value, FieldError> {
    let text = || match value {
        Value::String(text) => Ok(text.as_str()),
        _ => Err(FieldError::NotText),
    };
    if value == &Value::Null {
        return Ok(Value::Null);
    }
    let normalized = match (kind, field.as_str()) {
        (PageKind::Task, "priority") => {
            vocabulary.parse_task_priority(text()?)?.as_str().to_owned()
        }
        (PageKind::Task, "status") => vocabulary.parse_task_status(text()?)?.as_str().to_owned(),
        (PageKind::Task, "resolution") => vocabulary
            .parse_task_resolution(text()?)?
            .as_str()
            .to_owned(),
        (PageKind::Task, "title") => text()?.parse::<Title>()?.as_str().to_owned(),
        (PageKind::Task, "legacy_key") => text()?.to_owned(),
        (PageKind::Project, "status") => vocabulary
            .parse_project_status(text()?)?
            .as_str()
            .to_owned(),
        (PageKind::Project, "name" | "description" | "when_to_read") => {
            OneLine::try_from(text()?.to_owned())?.into()
        }
        _ => return Ok(value.clone()),
    };
    Ok(Value::String(normalized))
}

pub(crate) fn check_resolution(
    vocabulary: &Vocabulary,
    tip: &Page,
    edits: &[Assignment],
) -> Result<(), trail_task::Error> {
    let [status, resolution] = ["status", "resolution"].map(|key| value_at(tip, key));
    let next = |key, current| {
        edits
            .iter()
            .find_map(|edit| match edit {
                Assignment::Field { field, value } if field.as_str() == key => Some(value),
                _ => None,
            })
            .unwrap_or(current)
    };
    let before = trail_task::check_resolution(vocabulary, text(status), text(resolution));
    let after = trail_task::check_resolution(
        vocabulary,
        text(next("status", status)),
        text(next("resolution", resolution)),
    );
    if before == after { Ok(()) } else { after }
}

fn text(value: &Value) -> Option<&str> {
    match value {
        Value::String(word) => Some(word),
        _ => None,
    }
}
