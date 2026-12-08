use trail_jcs::Value;
use trail_keys::ProjectKey;
use trail_one_line::OneLine;
use trail_payload::Create;
use trail_schema::fields;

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
