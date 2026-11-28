use trail_id::{EntityId, ParseIdError};
use trail_jcs::Value;
use trail_payload::Create;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid trail.identity. Set it to a Trail identity ID.")]
    Configured(#[from] ParseIdError),
    #[error("missing or invalid Git {0}. Configure it as one nonempty line.")]
    GitUser(&'static str),
}

pub fn configured_id(value: Option<&str>) -> Result<Option<EntityId>, Error> {
    Ok(value.map(str::parse).transpose()?)
}

#[derive(Debug)]
pub struct Identity {
    name: String,
    email: String,
}

impl Identity {
    pub fn from_git_user(name: Option<String>, email: Option<String>) -> Result<Self, Error> {
        fn line(value: Option<String>, key: &'static str) -> Result<String, Error> {
            value
                .filter(|text| !text.is_empty() && !text.contains(['\r', '\n']))
                .ok_or(Error::GitUser(key))
        }
        Ok(Self {
            name: line(name, "user.name")?,
            email: line(email, "user.email")?,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn email(&self) -> &str {
        &self.email
    }

    pub fn create(&self) -> Create {
        Create {
            fields: [
                (field("name"), Value::String(self.name.clone())),
                (field("email"), Value::String(self.email.clone())),
            ]
            .into(),
            body: String::new(),
            placement: None,
        }
    }
}

fn field(name: &str) -> trail_payload::FieldName {
    name.parse().expect("known field names are valid")
}
