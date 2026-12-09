use std::{
    collections::{BTreeMap, HashMap},
    fmt,
};

use trail_id::EntityId;

use crate::prefix::{unique_length, unique_prefixes};
use crate::{MIN_KEY_LENGTH, ProjectKey, TaskRef};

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
            Self::NotFound(reference) => {
                write!(f, "No task matches `{}`", reference.escape_debug())
            }
            Self::Ambiguous { reference, .. } => {
                write!(
                    f,
                    "More than one task matches `{}`",
                    reference.escape_debug()
                )
            }
        }
    }
}

impl std::error::Error for ResolveError {}

/// The keys that refer to a task.
#[derive(Clone, Copy)]
pub struct TaskKeyEntry<'a> {
    pub id: EntityId,
    pub project_key: &'a ProjectKey,
    pub legacy_keys: &'a [String],
}

/// A row that carries the columns used for assigning and resolving keys.
pub trait TaskKeyRow {
    fn key_entry(&self) -> TaskKeyEntry<'_>;
}

impl TaskKeyRow for TaskKeyEntry<'_> {
    fn key_entry(&self) -> TaskKeyEntry<'_> {
        *self
    }
}

pub struct DisplayKeys<'a, R = TaskKeyEntry<'a>> {
    tasks: &'a [R],
}

impl<'a, R: TaskKeyRow> DisplayKeys<'a, R> {
    pub fn new(tasks: &'a [R]) -> Self {
        Self { tasks }
    }

    pub fn resolve_task(&self, reference: &TaskRef) -> Result<EntityId, ResolveError> {
        self.resolve_row(reference).map(|row| row.key_entry().id)
    }

    pub fn resolve_row(&self, reference: &TaskRef) -> Result<&'a R, ResolveError> {
        let (project, prefix) = reference.parts();
        self.resolve_prefix(reference.as_str(), project, prefix, 1)
    }

    pub fn resolve_mention(&self, input: &str) -> Result<EntityId, ResolveError> {
        let reference: TaskRef = input
            .parse()
            .map_err(|_| ResolveError::NotFound(input.to_owned()))?;
        let (project, prefix) = reference.parts();
        let project = project.ok_or_else(|| ResolveError::NotFound(input.to_owned()))?;
        self.resolve_prefix(reference.as_str(), Some(project), prefix, MIN_KEY_LENGTH)
            .map(|row| row.key_entry().id)
    }

    fn resolve_prefix(
        &self,
        reference: &str,
        project: Option<&str>,
        prefix: &str,
        minimum: usize,
    ) -> Result<&'a R, ResolveError> {
        let mut candidates = BTreeMap::new();
        let mut legacy_matches = Vec::new();
        for row in self.tasks {
            let task = row.key_entry();
            if project.is_none_or(|key| task.project_key.as_str() == key) {
                let encoded = task.id.to_string();
                // A full id must resolve even if every shorter spelling is reserved.
                if encoded == prefix {
                    return Ok(row);
                }
                if prefix.len() >= minimum && encoded.starts_with(prefix) {
                    candidates.insert(task.id, row);
                }
            }
            if project.is_some() && task.legacy_keys.iter().any(|key| key == reference) {
                legacy_matches.push((task.id, row));
            }
        }
        if let [(_, row)] = legacy_matches.as_slice() {
            return Ok(row);
        }
        candidates.extend(legacy_matches);
        let mut matches = candidates.into_iter();
        match (matches.next(), matches.next()) {
            (None, _) => Err(ResolveError::NotFound(reference.to_owned())),
            (Some((_, row)), None) => Ok(row),
            (Some((first, _)), Some((second, _))) => Err(ResolveError::Ambiguous {
                reference: reference.to_owned(),
                candidates: [first, second]
                    .into_iter()
                    .chain(matches.map(|(id, _)| id))
                    .collect(),
            }),
        }
    }

    /// The canonical key for one row, without labeling the other rows.
    pub fn key_for(&self, row: &R) -> String {
        let task = row.key_entry();
        let encoded = task.id.to_string();
        let others = self.tasks.iter().map(TaskKeyRow::key_entry);
        let same_project = others
            .clone()
            .filter(|other| other.id != task.id && other.project_key == task.project_key)
            .map(|other| other.id.to_string());
        let shortest = unique_length(&encoded, same_project);
        canonical_key(task.project_key.as_str(), &encoded, shortest, |key| {
            others.clone().all(|other| {
                other.id == task.id || !other.legacy_keys.iter().any(|legacy| legacy == key)
            })
        })
    }

    pub fn display_keys(&self) -> BTreeMap<EntityId, String> {
        let mut keys = BTreeMap::new();
        self.for_each_key(|row, key| {
            keys.insert(row.key_entry().id, key);
        });
        keys
    }

    pub fn for_each_key(&self, mut visit: impl FnMut(&'a R, String)) {
        let mut projects: BTreeMap<&str, BTreeMap<EntityId, &R>> = BTreeMap::new();
        let mut legacy_owners: HashMap<&str, Vec<EntityId>> = HashMap::new();
        for row in self.tasks {
            let task = row.key_entry();
            projects
                .entry(task.project_key.as_str())
                .or_default()
                .insert(task.id, row);
            for key in task.legacy_keys {
                legacy_owners.entry(key).or_default().push(task.id);
            }
        }
        for (project, group) in projects {
            for (id, shortest, row) in unique_prefixes(group) {
                let encoded = id.to_string();
                let key = canonical_key(project, &encoded, shortest.len(), |key| {
                    legacy_owners
                        .get(key)
                        .is_none_or(|owners| owners.iter().all(|owner| *owner == id))
                });
                visit(row, key);
            }
        }
    }
}

fn canonical_key(
    project: &str,
    encoded: &str,
    shortest: usize,
    available: impl Fn(&str) -> bool,
) -> String {
    (shortest..encoded.len())
        .map(|length| format!("{project}-{}", &encoded[..length]))
        .find(|key| available(key))
        .unwrap_or_else(|| format!("{project}-{encoded}"))
}
