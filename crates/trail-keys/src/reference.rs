use std::{fmt, str::FromStr};

use trail_id::has_only_id_symbols;

use crate::project::is_project_key;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRef {
    text: String,
    dash: Option<usize>,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "{0:?} is not a task key or ID. Use a task key such as APP-9dv4, a task ID, or the first characters of an ID."
)]
pub struct InvalidTaskRef(String);

impl FromStr for TaskRef {
    type Err = InvalidTaskRef;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let dash = text.find('-');
        let prefix = dash.map_or(text, |i| &text[i + 1..]);
        if prefix.is_empty()
            || !has_only_id_symbols(prefix)
            || dash.is_some_and(|i| !is_project_key(&text[..i]))
        {
            return Err(InvalidTaskRef(text.to_owned()));
        }
        Ok(Self {
            text: text.to_owned(),
            dash,
        })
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
