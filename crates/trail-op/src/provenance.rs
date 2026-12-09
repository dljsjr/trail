use std::{fmt, str::FromStr};

use trail_object_id::ObjectId;

use crate::Error;

/// A non-root UTF-8 path in a Git tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportPath(String);

impl ImportPath {
    pub fn component(name: &str) -> Result<Self, Error> {
        if name.contains('/') || !path_component(name) {
            return Err(invalid_path());
        }
        Ok(Self(name.to_owned()))
    }

    pub fn join(&self, child: &Self) -> Self {
        Self(format!("{self}/{child}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for ImportPath {
    type Err = Error;

    fn from_str(path: &str) -> Result<Self, Self::Err> {
        if !path.split('/').all(path_component) {
            return Err(invalid_path());
        }
        Ok(Self(path.to_owned()))
    }
}

impl fmt::Display for ImportPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

fn path_component(part: &str) -> bool {
    !matches!(part, "" | "." | "..") && !part.chars().any(char::is_control)
}

fn invalid_path() -> Error {
    Error::WrongForm {
        member: "provenance.path",
        expected: "a path relative to the source commit's root, without control characters",
    }
}

/// The Git snapshot and path that supplied a task or project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportProvenance {
    commit: ObjectId,
    path: ImportPath,
}

impl ImportProvenance {
    pub fn new(commit: ObjectId, path: &str) -> Result<Self, Error> {
        Ok(Self::from_path(commit, path.parse()?))
    }

    pub fn from_path(commit: ObjectId, path: ImportPath) -> Self {
        Self { commit, path }
    }

    pub fn commit(&self) -> ObjectId {
        self.commit
    }

    pub fn path(&self) -> &str {
        self.path.as_str()
    }
}
