use trail_jcs::Value;
use trail_one_line::{InvalidTitle, Title};
use trail_payload::FieldName;
use trail_schema::{Schema, TaskResolution, TaskStatus, UnknownValue, fields};

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum FieldValueError {
    #[error("This field can't be unset")]
    Required,
    #[error("The value must be text")]
    NotText,
    #[error("The value must be a list of distinct strings")]
    NotStringSet,
    #[error("The value isn't in Trail's vocabulary")]
    Schema(#[from] UnknownValue),
    #[error("The title isn't valid")]
    Title(#[from] InvalidTitle),
}

pub enum ReadField {
    Json(Value),
    Status(TaskStatus),
    Resolution(TaskResolution),
}

pub fn read_field(
    field: &FieldName,
    value: Option<&Value>,
    schema: &Schema,
) -> Result<Option<ReadField>, FieldValueError> {
    let Some(value) = value else {
        return if fields::is_required_on_create(trail_op::EntityType::Task, field) {
            Err(FieldValueError::Required)
        } else {
            Ok(None)
        };
    };
    let text = || value.as_str().ok_or(FieldValueError::NotText);
    let normalized = match field {
        field if field == &fields::PRIORITY => {
            schema.parse_task_priority(text()?)?.as_str().to_owned()
        }
        field if field == &fields::STATUS => {
            return Ok(Some(ReadField::Status(schema.parse_task_status(text()?)?)));
        }
        field if field == &fields::RESOLUTION => {
            return Ok(Some(ReadField::Resolution(
                schema.parse_task_resolution(text()?)?,
            )));
        }
        field if field == &fields::TITLE => text()?.parse::<Title>()?.as_str().to_owned(),
        field if field == &fields::LEGACY_KEYS => {
            let sorted = fields::sorted_strings(value).ok_or(FieldValueError::NotStringSet)?;
            return Ok((!sorted.is_empty()).then(|| {
                ReadField::Json(Value::Array(
                    sorted
                        .into_iter()
                        .map(|text| Value::String(text.to_owned()))
                        .collect(),
                ))
            }));
        }
        _ => return Ok(Some(ReadField::Json(value.clone()))),
    };
    Ok(Some(ReadField::Json(Value::String(normalized))))
}
