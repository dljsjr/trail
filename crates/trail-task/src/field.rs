use trail_jcs::Value;
use trail_payload::FieldName;
use trail_vocab::{UnknownValue, Vocabulary};

use crate::Title;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum FieldValueError {
    #[error("This field can't be unset")]
    Required,
    #[error("The value must be text or `null`")]
    NotText,
    #[error("The value isn't in Trail's vocabulary")]
    Vocabulary(#[from] UnknownValue),
    #[error("The title isn't valid")]
    Title(#[from] crate::Error),
}

pub fn read_field(
    field: &FieldName,
    value: &Value,
    vocabulary: &Vocabulary,
) -> Result<Value, FieldValueError> {
    if value == &Value::Null {
        return if matches!(field.as_str(), "title" | "status" | "priority" | "reporter") {
            Err(FieldValueError::Required)
        } else {
            Ok(Value::Null)
        };
    }
    let text = || match value {
        Value::String(text) => Ok(text.as_str()),
        _ => Err(FieldValueError::NotText),
    };
    let normalized = match field.as_str() {
        "priority" => vocabulary.parse_task_priority(text()?)?.as_str().to_owned(),
        "status" => vocabulary.parse_task_status(text()?)?.as_str().to_owned(),
        "resolution" => vocabulary
            .parse_task_resolution(text()?)?
            .as_str()
            .to_owned(),
        "title" => text()?.parse::<Title>()?.as_str().to_owned(),
        "legacy_key" => text()?.to_owned(),
        _ => return Ok(value.clone()),
    };
    Ok(Value::String(normalized))
}
