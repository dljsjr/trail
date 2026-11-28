use trail_jcs::Value;
use trail_keys::ProjectKey;
use trail_payload::Create;
use trail_text::OneLine;
use trail_vocab::ProjectStatus;

#[derive(Debug, thiserror::Error)]
#[error("invalid project {0}")]
pub struct Multiline(&'static str, #[source] trail_text::Multiline);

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
        name: String,
        description: Option<String>,
        when_to_read: Option<String>,
        status: Option<ProjectStatus>,
    ) -> Result<Self, Multiline> {
        let line =
            |field, value| OneLine::try_from(value).map_err(|source| Multiline(field, source));
        Ok(Self {
            key,
            name: line("name", name)?,
            description: description
                .map(|value| line("description", value))
                .transpose()?,
            when_to_read: when_to_read
                .map(|value| line("when_to_read", value))
                .transpose()?,
            status,
        })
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
