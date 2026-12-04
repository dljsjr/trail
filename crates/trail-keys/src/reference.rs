use std::{fmt, str::FromStr};

use trail_id::{EntityId, has_only_id_symbols};

use crate::project::is_project_key;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRef {
    text: String,
    dash: Option<usize>,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("must be a task key or a task ID")]
pub struct InvalidTaskRef;

impl FromStr for TaskRef {
    type Err = InvalidTaskRef;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let dash = text.find('-');
        let prefix = dash.map_or(text, |i| &text[i + 1..]);
        if prefix.is_empty()
            || !has_only_id_symbols(prefix)
            || dash.is_some_and(|i| !is_project_key(&text[..i]))
        {
            return Err(InvalidTaskRef);
        }
        Ok(Self {
            text: text.to_owned(),
            dash,
        })
    }
}

impl From<EntityId> for TaskRef {
    fn from(id: EntityId) -> Self {
        Self {
            text: id.to_string(),
            dash: None,
        }
    }
}

impl TaskRef {
    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub(crate) fn parts(&self) -> (Option<&str>, &str) {
        self.dash.map_or((None, self.as_str()), |i| {
            (Some(&self.text[..i]), &self.text[i + 1..])
        })
    }
}

impl fmt::Display for TaskRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
