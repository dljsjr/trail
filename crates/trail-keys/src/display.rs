use std::fmt;

use trail_id::EntityId;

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
    candidates: impl FnMut(TaskQuery<'_>) -> Result<Vec<(EntityId, T)>, E>,
) -> Result<T, E> {
    resolve_with_minimum(reference, 1, candidates)
}

pub fn resolve_mention_with<T: Copy, E: From<ResolveError>>(
    reference: &TaskRef,
    candidates: impl FnMut(TaskQuery<'_>) -> Result<Vec<(EntityId, T)>, E>,
) -> Result<T, E> {
    resolve_with_minimum(reference, MIN_KEY_LENGTH, candidates)
}

fn resolve_with_minimum<T: Copy, E: From<ResolveError>>(
    reference: &TaskRef,
    minimum: usize,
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
    if full.is_none() && text.len() >= minimum {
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
    mut available: impl FnMut(&str) -> Result<bool, E>,
) -> Result<String, E> {
    let encoded = id.to_string();
    let Some(project) = project else {
        return Ok(encoded);
    };
    let shared = neighbors
        .into_iter()
        .filter(|&other| other != id)
        .map(|other| {
            encoded
                .bytes()
                .zip(other.to_string().bytes())
                .take_while(|(a, b)| a == b)
                .count()
        })
        .max()
        .unwrap_or(0);
    for length in MIN_KEY_LENGTH.max(shared + 1)..encoded.len() {
        let key = format!("{project}-{}", &encoded[..length]);
        if available(&key)? {
            return Ok(key);
        }
    }
    Ok(format!("{project}-{encoded}"))
}

#[cfg(test)]
mod tests;
