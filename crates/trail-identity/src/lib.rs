use trail_jcs::Value;
use trail_payload::Create;
use trail_text::{Multiline, OneLine};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("The Git setting {0} is empty or missing. Set it with `git config {0} <value>`.")]
    GitUser(&'static str),
    #[error("The Git setting {0} is not valid.")]
    UserLine(&'static str, #[source] Multiline),
}

#[derive(Debug)]
pub struct Identity {
    name: OneLine,
    email: OneLine,
}

impl Identity {
    pub fn from_git_user(name: Option<String>, email: Option<String>) -> Result<Self, Error> {
        fn line(value: Option<String>, key: &'static str) -> Result<OneLine, Error> {
            let value = value
                .filter(|text| !text.is_empty())
                .ok_or(Error::GitUser(key))?;
            OneLine::try_from(value).map_err(|source| Error::UserLine(key, source))
        }
        Ok(Self {
            name: line(name, "user.name")?,
            email: line(email, "user.email")?,
        })
    }

    pub fn name(&self) -> &str {
        self.name.as_str()
    }

    pub fn email(&self) -> &str {
        self.email.as_str()
    }

    pub fn create(&self) -> Create {
        Create {
            fields: [
                (field("name"), Value::String(self.name().into())),
                (field("email"), Value::String(self.email().into())),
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
