use trail_jcs::Value;
use trail_keys::ProjectKey;
use trail_payload::Create;
use trail_text::OneLine;
use trail_vocab::ProjectStatus;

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
