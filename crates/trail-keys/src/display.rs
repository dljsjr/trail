use std::{
    collections::{BTreeMap, HashMap},
    convert::Infallible,
    fmt,
};

use trail_id::EntityId;

use crate::prefix::{for_each_unique_prefix, unique_length};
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

/// Requests only the candidates that can affect one reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskQuery<'a> {
    Exact {
        id: EntityId,
        project: Option<&'a str>,
    },
    Legacy(&'a str),
    Prefix {
        text: &'a str,
        project: Option<&'a str>,
    },
}

pub fn resolve_with<T: Copy, E: From<ResolveError>>(
    reference: &TaskRef,
    mut candidates: impl FnMut(TaskQuery<'_>) -> Result<Vec<(EntityId, T)>, E>,
) -> Result<T, E> {
    let (project, text) = reference.parts();
    let full = text.parse::<EntityId>().ok();
    if let Some(id) = full
        && let Some(&(_, found)) = candidates(TaskQuery::Exact { id, project })?.first()
    {
        return Ok(found);
    }
    let mut matches = if project.is_some() {
        candidates(TaskQuery::Legacy(reference.as_str()))?
    } else {
        Vec::new()
    };
    if let [(_, found)] = matches.as_slice() {
        return Ok(*found);
    }
    if full.is_none() {
        matches.extend(candidates(TaskQuery::Prefix { text, project })?);
    }
    matches.sort_unstable_by_key(|(id, _)| *id);
    matches.dedup_by_key(|(id, _)| *id);
    match matches.as_slice() {
        [] => Err(ResolveError::NotFound(reference.as_str().to_owned()).into()),
        [(_, found)] => Ok(*found),
        _ => Err(ResolveError::Ambiguous {
            reference: reference.as_str().to_owned(),
            candidates: matches.into_iter().map(|(id, _)| id).collect(),
        }
        .into()),
    }
}

/// The key for a task using only neighboring IDs and legacy claims.
///
/// Pass every task with the same project key whose ID shares at least
/// `MIN_KEY_LENGTH` symbols. No other ID can lengthen the key.
pub fn key_with<E>(
    id: EntityId,
    project: Option<&ProjectKey>,
    neighbors: impl IntoIterator<Item = EntityId>,
    available: impl FnMut(&str) -> Result<bool, E>,
) -> Result<String, E> {
    let encoded = id.to_string();
    let Some(project) = project else {
        return Ok(encoded);
    };
    let others = neighbors
        .into_iter()
        .filter(|&other| other != id)
        .map(|other| other.to_string());
    let shortest = unique_length(&encoded, others);
    canonical_key(project.as_str(), &encoded, shortest, available)
}

/// The keys that refer to a task.
#[derive(Clone, Copy)]
pub struct TaskKeyEntry<'a> {
    pub id: EntityId,
    pub project_key: Option<&'a ProjectKey>,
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
    /// Create a lookup over one row per task.
    pub fn new(tasks: &'a [R]) -> Self {
        Self { tasks }
    }

    pub fn resolve_task(&self, reference: &TaskRef) -> Result<EntityId, ResolveError> {
        self.resolve_row(reference).map(|row| row.key_entry().id)
    }

    pub fn resolve_row(&self, reference: &TaskRef) -> Result<&'a R, ResolveError> {
        resolve_with(reference, |query| {
            let project_matches = |task: TaskKeyEntry<'_>, project: Option<&str>| {
                project.is_none_or(|key| task.project_key.is_some_and(|p| p.as_str() == key))
            };
            Ok(self
                .tasks
                .iter()
                .filter_map(|row| {
                    let task = row.key_entry();
                    let matches = match query {
                        TaskQuery::Exact { id, project } => {
                            task.id == id && project_matches(task, project)
                        }
                        TaskQuery::Legacy(text) => task.legacy_keys.iter().any(|key| key == text),
                        TaskQuery::Prefix { text, project } => {
                            project_matches(task, project) && task.id.to_string().starts_with(text)
                        }
                    };
                    matches.then_some((task.id, row))
                })
                .collect())
        })
    }

    /// The canonical key for one row, without labeling the other rows.
    pub fn key_for(&self, row: &R) -> String {
        let task = row.key_entry();
        let others = self.tasks.iter().map(TaskKeyRow::key_entry);
        let same_project = others
            .clone()
            .filter(|other| other.project_key == task.project_key)
            .map(|other| other.id);
        infallible(key_with(task.id, task.project_key, same_project, |key| {
            Ok(others.clone().all(|other| {
                other.id == task.id || !other.legacy_keys.iter().any(|legacy| legacy == key)
            }))
        }))
    }

    pub fn display_keys(&self) -> BTreeMap<EntityId, String> {
        self.keys_matching(|_| true)
    }

    pub fn for_each_key(&self, visit: impl FnMut(&'a R, String)) {
        self.for_each_key_matching(|_| true, visit);
    }

    /// Names only the requested rows, but accounts for every row and alias.
    pub fn keys_matching(&self, include: impl Fn(EntityId) -> bool) -> BTreeMap<EntityId, String> {
        let mut keys = BTreeMap::new();
        self.for_each_key_matching(include, |row, key| {
            keys.insert(row.key_entry().id, key);
        });
        keys
    }

    fn for_each_key_matching(
        &self,
        include: impl Fn(EntityId) -> bool,
        mut visit: impl FnMut(&'a R, String),
    ) {
        let mut projects: BTreeMap<&str, BTreeMap<EntityId, &R>> = BTreeMap::new();
        let mut legacy_owners: HashMap<&str, Vec<EntityId>> = HashMap::new();
        for row in self.tasks {
            let task = row.key_entry();
            if let Some(project) = task.project_key {
                projects
                    .entry(project.as_str())
                    .or_default()
                    .insert(task.id, row);
            } else if include(task.id) {
                visit(row, task.id.to_string());
            }
            for key in task.legacy_keys {
                legacy_owners.entry(key).or_default().push(task.id);
            }
        }
        for (project, group) in projects {
            for_each_unique_prefix(group, |id, encoded, shortest, row| {
                if !include(id) {
                    return;
                }
                let key = infallible(canonical_key(project, encoded, shortest, |key| {
                    Ok(legacy_owners
                        .get(key)
                        .is_none_or(|owners| owners.iter().all(|owner| *owner == id)))
                }));
                visit(row, key);
            });
        }
    }
}

#[cfg(test)]
mod tests;

fn canonical_key<E>(
    project: &str,
    encoded: &str,
    shortest: usize,
    mut available: impl FnMut(&str) -> Result<bool, E>,
) -> Result<String, E> {
    for length in shortest..encoded.len() {
        let key = format!("{project}-{}", &encoded[..length]);
        if available(&key)? {
            return Ok(key);
        }
    }
    Ok(format!("{project}-{encoded}"))
}

fn infallible<T>(result: Result<T, Infallible>) -> T {
    match result {
        Ok(value) => value,
        Err(never) => match never {},
    }
}
