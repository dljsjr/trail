use std::{collections::BTreeSet, fmt};

use trail_id::{EntityId, has_only_id_symbols};

use crate::{ProjectKey, project::is_project_key};

#[derive(Debug, PartialEq, Eq)]
pub enum ResolveError {
    NotFound(String),
    Ambiguous {
        reference: String,
        candidates: Vec<EntityId>,
    },
}

impl fmt::Display for ResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(reference) => write!(f, "no task matches {reference:?}"),
            Self::Ambiguous {
                reference,
                candidates,
            } => {
                let ids: Vec<_> = candidates.iter().map(ToString::to_string).collect();
                write!(
                    f,
                    "ambiguous task reference {reference:?}: {}",
                    ids.join(", ")
                )
            }
        }
    }
}

impl std::error::Error for ResolveError {}

pub struct TaskKeyEntry<'a> {
    pub id: EntityId,
    pub project_key: Option<&'a ProjectKey>,
    pub legacy_key: Option<&'a str>,
}

pub struct BoardKeys<'a> {
    tasks: &'a [TaskKeyEntry<'a>],
    min_key_length: usize,
}

impl<'a> BoardKeys<'a> {
    /// Takes the minimum key length from the already parsed store config.
    pub fn new(tasks: &'a [TaskKeyEntry<'a>], min_key_length: usize) -> Self {
        Self {
            tasks,
            min_key_length,
        }
    }

    pub fn resolve(&self, reference: &str) -> Result<EntityId, ResolveError> {
        let (project, prefix) = match reference.split_once('-') {
            Some((project, prefix)) => (Some(project), prefix),
            None => (None, reference),
        };
        self.resolve_prefix(reference, project, prefix, 1)
    }

    pub fn resolve_mention(&self, reference: &str) -> Result<EntityId, ResolveError> {
        let (project, prefix) = reference
            .split_once('-')
            .ok_or_else(|| ResolveError::NotFound(reference.to_owned()))?;
        self.resolve_prefix(reference, Some(project), prefix, self.min_key_length)
    }

    fn resolve_prefix(
        &self,
        reference: &str,
        project: Option<&str>,
        prefix: &str,
        minimum: usize,
    ) -> Result<EntityId, ResolveError> {
        if project.is_some_and(|key| {
            !is_project_key(key) || prefix.is_empty() || !has_only_id_symbols(prefix)
        }) {
            return Err(ResolveError::NotFound(reference.to_owned()));
        }

        let mut candidates = BTreeSet::new();
        for task in self.tasks {
            if project.is_none_or(|key| task.project_key.map(ProjectKey::as_str) == Some(key)) {
                let encoded = task.id.to_string();
                // A full id must resolve even if every shorter spelling is reserved.
                if encoded == prefix {
                    return Ok(task.id);
                }
                if prefix.len() >= minimum && encoded.starts_with(prefix) {
                    candidates.insert(task.id);
                }
            }
            if project.is_some() && task.legacy_key == Some(reference) {
                candidates.insert(task.id);
            }
        }
        unique_candidate(reference, candidates)
    }

    pub fn display_key(&self, id: EntityId) -> Option<String> {
        let task = self.tasks.iter().find(|task| task.id == id)?;
        let encoded = id.to_string();
        let Some(project) = task.project_key else {
            return Some(encoded);
        };
        let shortest = self
            .tasks
            .iter()
            .filter(|other| other.id != id && other.project_key == Some(project))
            .map(|other| 1 + shared_prefix(&encoded, &other.id.to_string()))
            .fold(self.min_key_length, usize::max);
        let key = (shortest..encoded.len())
            .map(|length| format!("{project}-{}", &encoded[..length]))
            .find(|key| {
                !self
                    .tasks
                    .iter()
                    .any(|other| other.id != id && other.legacy_key == Some(key.as_str()))
            })
            .unwrap_or_else(|| format!("{project}-{encoded}"));
        Some(key)
    }
}

fn unique_candidate(
    reference: &str,
    candidates: BTreeSet<EntityId>,
) -> Result<EntityId, ResolveError> {
    let candidates: Vec<_> = candidates.into_iter().collect();
    match candidates.as_slice() {
        [] => Err(ResolveError::NotFound(reference.to_owned())),
        [id] => Ok(*id),
        _ => Err(ResolveError::Ambiguous {
            reference: reference.to_owned(),
            candidates,
        }),
    }
}

fn shared_prefix(left: &str, right: &str) -> usize {
    left.bytes()
        .zip(right.bytes())
        .take_while(|(a, b)| a == b)
        .count()
}
