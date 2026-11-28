use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fmt,
};

use trail_config::MinKeyLength;
use trail_id::EntityId;

use crate::{ProjectKey, TaskRef};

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

/// A projected task. Its project key can be absent in a partial clone.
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
    pub fn new(tasks: &'a [TaskKeyEntry<'a>], min_key_length: MinKeyLength) -> Self {
        Self {
            tasks,
            min_key_length: usize::from(min_key_length.get()),
        }
    }

    pub fn resolve(&self, input: &str) -> Result<EntityId, ResolveError> {
        let reference = input
            .parse()
            .map_err(|_| ResolveError::NotFound(input.to_owned()))?;
        self.resolve_task(&reference)
    }

    pub fn resolve_task(&self, reference: &TaskRef) -> Result<EntityId, ResolveError> {
        let (project, prefix) = reference.parts();
        self.resolve_prefix(reference.as_str(), project, prefix, 1)
    }

    pub fn resolve_mention(&self, input: &str) -> Result<EntityId, ResolveError> {
        let reference: TaskRef = input
            .parse()
            .map_err(|_| ResolveError::NotFound(input.to_owned()))?;
        let (project, prefix) = reference.parts();
        let project = project.ok_or_else(|| ResolveError::NotFound(input.to_owned()))?;
        self.resolve_prefix(
            reference.as_str(),
            Some(project),
            prefix,
            self.min_key_length,
        )
    }

    fn resolve_prefix(
        &self,
        reference: &str,
        project: Option<&str>,
        prefix: &str,
        minimum: usize,
    ) -> Result<EntityId, ResolveError> {
        let mut candidates = BTreeSet::new();
        let mut legacy_matches = Vec::new();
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
                legacy_matches.push(task.id);
            }
        }
        if let [id] = legacy_matches.as_slice() {
            return Ok(*id);
        }
        candidates.extend(legacy_matches);
        unique_candidate(reference, candidates)
    }

    pub fn display_keys(&self) -> BTreeMap<EntityId, String> {
        let mut keys = BTreeMap::new();
        let mut projects: BTreeMap<&str, Vec<(EntityId, String)>> = BTreeMap::new();
        let mut legacy_owners: HashMap<&str, Vec<EntityId>> = HashMap::new();
        for task in self.tasks {
            let encoded = task.id.to_string();
            if let Some(project) = task.project_key {
                projects
                    .entry(project.as_str())
                    .or_default()
                    .push((task.id, encoded));
            } else {
                keys.insert(task.id, encoded);
            }
            if let Some(key) = task.legacy_key {
                legacy_owners.entry(key).or_default().push(task.id);
            }
        }
        for (project, mut group) in projects {
            group.sort_unstable_by_key(|(id, _)| *id);
            for (index, (id, encoded)) in group.iter().enumerate() {
                let neighbors = [
                    index.checked_sub(1).map(|i| &group[i]),
                    group.get(index + 1),
                ];
                let shortest = neighbors
                    .into_iter()
                    .flatten()
                    .map(|(_, other)| 1 + shared_prefix(encoded, other))
                    .fold(self.min_key_length, usize::max);
                let key = (shortest..encoded.len())
                    .map(|length| format!("{project}-{}", &encoded[..length]))
                    .find(|key| {
                        legacy_owners
                            .get(key.as_str())
                            .is_none_or(|owners| owners.iter().all(|owner| owner == id))
                    })
                    .unwrap_or_else(|| format!("{project}-{encoded}"));
                keys.insert(*id, key);
            }
        }
        keys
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
