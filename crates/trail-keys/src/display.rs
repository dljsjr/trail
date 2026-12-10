use std::{
    collections::{BTreeMap, HashMap},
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
        let (project, prefix) = reference.parts();
        let reference = reference.as_str();
        let in_project = |task: TaskKeyEntry<'_>| {
            project.is_none_or(|key| task.project_key.is_some_and(|p| p.as_str() == key))
        };
        let full_id = prefix.parse::<EntityId>().ok();
        if let Some(id) = full_id
            && let Some(row) = self.tasks.iter().find(|row| {
                let task = row.key_entry();
                task.id == id && in_project(task)
            })
        {
            return Ok(row);
        }

        let qualified = if project.is_some() { self.tasks } else { &[] };
        let mut legacy = qualified.iter().filter_map(|row| {
            let task = row.key_entry();
            task.legacy_keys
                .iter()
                .any(|key| key == reference)
                .then_some((task.id, row))
        });
        let legacy_head = [legacy.next(), legacy.next()];
        if let [Some((_, row)), None] = legacy_head {
            return Ok(row);
        }

        let prefix_rows = if full_id.is_none() { self.tasks } else { &[] };
        let mut matches = prefix_rows
            .iter()
            .filter_map(|row| {
                let task = row.key_entry();
                (in_project(task) && task.id.to_string().starts_with(prefix))
                    .then_some((task.id, row))
            })
            .chain(legacy_head.into_iter().flatten())
            .chain(legacy);
        match (matches.next(), matches.next()) {
            (None, _) => Err(ResolveError::NotFound(reference.to_owned())),
            (Some((_, row)), None) => Ok(row),
            (Some((first, _)), Some((second, _))) => {
                // Two legacy owners already mean ambiguity. List each task once,
                // even if its prefix also matches.
                let mut candidates: Vec<_> = [first, second]
                    .into_iter()
                    .chain(matches.map(|(id, _)| id))
                    .collect();
                candidates.sort_unstable();
                candidates.dedup();
                Err(ResolveError::Ambiguous {
                    reference: reference.to_owned(),
                    candidates,
                })
            }
        }
    }

    /// The canonical key for one row, without labeling the other rows.
    pub fn key_for(&self, row: &R) -> String {
        let task = row.key_entry();
        let encoded = task.id.to_string();
        let Some(project) = task.project_key else {
            return encoded;
        };
        let others = self.tasks.iter().map(TaskKeyRow::key_entry);
        let same_project = others
            .clone()
            .filter(|other| other.id != task.id && other.project_key == task.project_key)
            .map(|other| other.id.to_string());
        let shortest = unique_length(&encoded, same_project);
        canonical_key(project.as_str(), &encoded, shortest, |key| {
            others.clone().all(|other| {
                other.id == task.id || !other.legacy_keys.iter().any(|legacy| legacy == key)
            })
        })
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
                let key = canonical_key(project, encoded, shortest, |key| {
                    legacy_owners
                        .get(key)
                        .is_none_or(|owners| owners.iter().all(|owner| *owner == id))
                });
                visit(row, key);
            });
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
