use trail_jcs::Value;
use trail_keys::ProjectKey;
use trail_payload::Create;
use trail_vocab::ProjectStatus;

#[derive(Debug, thiserror::Error)]
#[error("project {0} must fit on one line")]
pub struct Multiline(&'static str);

#[derive(Debug)]
pub struct Draft {
    key: ProjectKey,
    name: String,
    description: Option<String>,
    when_to_read: Option<String>,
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
        for (field, value) in [
            ("name", Some(name.as_str())),
            ("description", description.as_deref()),
            ("when_to_read", when_to_read.as_deref()),
        ] {
            if value.is_some_and(|line| line.contains(['\r', '\n'])) {
                return Err(Multiline(field));
            }
        }
        Ok(Self {
            key,
            name,
            description,
            when_to_read,
            status,
        })
    }

    pub fn key(&self) -> &ProjectKey {
        &self.key
    }

    pub fn create(self) -> Create {
        let fields = [
            ("key", Some(self.key.to_string())),
            ("name", Some(self.name)),
            ("description", self.description),
            ("when_to_read", self.when_to_read),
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
