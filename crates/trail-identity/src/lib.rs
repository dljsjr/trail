use std::fmt;

use trail_jcs::Value;
use trail_one_line::OneLine;
use trail_payload::Create;

/// The Git setting that an identity comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserSetting {
    Name,
    Email,
}

impl fmt::Display for UserSetting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Name => "user.name",
            Self::Email => "user.email",
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Git setting `{0}` isn't set")]
    GitUser(UserSetting),
    #[error("Git setting `{0}` must be a single line")]
    UserLine(UserSetting),
}

#[derive(Debug)]
pub struct Identity {
    name: OneLine,
    email: OneLine,
}

impl Identity {
    pub fn from_git_user(name: Option<String>, email: Option<String>) -> Result<Self, Error> {
        fn line(value: Option<String>, key: UserSetting) -> Result<OneLine, Error> {
            let value = value
                .filter(|text| !text.is_empty())
                .ok_or(Error::GitUser(key))?;
            OneLine::try_from(value).map_err(|_| Error::UserLine(key))
        }
        Ok(Self {
            name: line(name, UserSetting::Name)?,
            email: line(email, UserSetting::Email)?,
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
