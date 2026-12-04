use trail_jcs::Value;
use trail_keys::ProjectKey;
use trail_one_line::OneLine;
use trail_payload::{Create, FieldName};
use trail_schema::{Schema, UnknownValue, fields};

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum FieldValueError {
    #[error("This field can't be unset")]
    Required,
    #[error("The value must be text")]
    NotText,
    #[error("The status isn't in Trail's vocabulary")]
    Status(#[from] UnknownValue),
    #[error("The value must be on one line")]
    Line(#[from] trail_one_line::Multiline),
}

pub fn read_field(
    field: &FieldName,
    value: Option<&Value>,
    schema: &Schema,
) -> Result<Option<Value>, FieldValueError> {
    let Some(value) = value else {
        return if fields::is_required_on_create(trail_op::EntityType::Project, field) {
            Err(FieldValueError::Required)
        } else {
            Ok(None)
        };
    };
    let text = || value.as_str().ok_or(FieldValueError::NotText);
    let normalized = if field == &fields::STATUS {
        schema.parse_project_status(text()?)?.as_str().to_owned()
    } else if [&fields::NAME, &fields::DESCRIPTION, &fields::WHEN_TO_READ].contains(&field) {
        text()?.parse::<OneLine>()?.into()
    } else {
        return Ok(Some(value.clone()));
    };
    Ok(Some(Value::String(normalized)))
}

#[derive(Debug)]
pub struct Draft {
    key: ProjectKey,
    name: OneLine,
    description: Option<OneLine>,
    when_to_read: Option<OneLine>,
}

impl Draft {
    pub fn new(
        key: ProjectKey,
        name: OneLine,
        description: Option<OneLine>,
        when_to_read: Option<OneLine>,
    ) -> Self {
        Self {
            key,
            name,
            description,
            when_to_read,
        }
    }

    pub fn key(&self) -> &ProjectKey {
        &self.key
    }

    pub fn create(self) -> Create {
        let fields = [
            (fields::KEY, Some(self.key.to_string())),
            (fields::NAME, Some(self.name.into())),
            (fields::DESCRIPTION, self.description.map(Into::into)),
            (fields::WHEN_TO_READ, self.when_to_read.map(Into::into)),
        ];
        Create {
            fields: fields
                .into_iter()
                .filter_map(|(key, value)| value.map(|word| (key, Value::String(word))))
                .collect(),
            body: String::new(),
            placement: None,
        }
    }
}
