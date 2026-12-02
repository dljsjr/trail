use trail_jcs::Value;
use trail_keys::ProjectKey;
use trail_payload::{Create, FieldName};
use trail_text::OneLine;
use trail_vocab::{ProjectStatus, UnknownValue, Vocabulary};

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum FieldValueError {
    #[error("This field can't be unset")]
    Required,
    #[error("The value must be text or `null`")]
    NotText,
    #[error("The status isn't in Trail's vocabulary")]
    Status(#[from] UnknownValue),
    #[error("The value must be on one line")]
    Line(#[from] trail_text::Multiline),
}

pub fn read_field(
    field: &FieldName,
    value: &Value,
    vocabulary: &Vocabulary,
) -> Result<Value, FieldValueError> {
    if value == &Value::Null {
        return if matches!(field.as_str(), "key" | "name") {
            Err(FieldValueError::Required)
        } else {
            Ok(Value::Null)
        };
    }
    let text = || match value {
        Value::String(text) => Ok(text.as_str()),
        _ => Err(FieldValueError::NotText),
    };
    match field.as_str() {
        "status" => Ok(Value::String(
            vocabulary
                .parse_project_status(text()?)?
                .as_str()
                .to_owned(),
        )),
        "name" | "description" | "when_to_read" => {
            Ok(Value::String(OneLine::try_from(text()?.to_owned())?.into()))
        }
        _ => Ok(value.clone()),
    }
}

#[derive(Debug)]
pub struct Draft {
    key: ProjectKey,
    name: OneLine,
    description: Option<OneLine>,
    when_to_read: Option<OneLine>,
    status: Option<ProjectStatus>,
}

impl Draft {
    pub fn new(
        key: ProjectKey,
        name: OneLine,
        description: Option<OneLine>,
        when_to_read: Option<OneLine>,
        status: Option<ProjectStatus>,
    ) -> Self {
        Self {
            key,
            name,
            description,
            when_to_read,
            status,
        }
    }

    pub fn key(&self) -> &ProjectKey {
        &self.key
    }

    pub fn create(self) -> Create {
        let fields = [
            ("key", Some(self.key.to_string())),
            ("name", Some(self.name.into())),
            ("description", self.description.map(Into::into)),
            ("when_to_read", self.when_to_read.map(Into::into)),
            (
                "status",
                self.status.map(|status| status.as_str().to_owned()),
            ),
        ];
        Create {
            fields: fields
                .into_iter()
                .filter_map(|(key, value)| {
                    value.map(|word| {
                        (
                            key.parse().expect("known field names are valid"),
                            Value::String(word),
                        )
                    })
                })
                .collect(),
            body: String::new(),
            placement: None,
        }
    }
}
