use std::borrow::Borrow;
use std::fmt;
use std::str::FromStr;

/// The path of a task or project file relative to the task directory, with `/`
/// between its two components: a directory, and a Markdown file in it. Both are
/// named with ASCII letters, digits, and `-`, so the path can't leave the task
/// directory.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct TaskPath(String);

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("Not the path of a task file: `{}`", .0.escape_debug())]
pub struct InvalidTaskPath(String);

impl TaskPath {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for TaskPath {
    type Err = InvalidTaskPath;

    fn from_str(text: &str) -> Result<Self, InvalidTaskPath> {
        let named = |name: &str| {
            !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        };
        text.split_once('/')
            .and_then(|(directory, file)| Some((directory, file.strip_suffix(".md")?)))
            .filter(|(directory, stem)| named(directory) && named(stem))
            .map(|_| Self(text.to_owned()))
            .ok_or_else(|| InvalidTaskPath(text.to_owned()))
    }
}

impl Borrow<str> for TaskPath {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TaskPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
