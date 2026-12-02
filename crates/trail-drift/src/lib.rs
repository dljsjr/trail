use std::collections::BTreeSet;

use trail_id::EntityId;
use trail_jcs::Value;
use trail_keys::{BoardKeys, InvalidTaskRef, ResolveError};
use trail_page::{Entry, Page};
use trail_payload::{Assignment, FieldName, InvalidFieldName, Relation, RelationType};
use trail_vocab::Vocabulary;

mod diagnostic;

pub use diagnostic::{Diagnostic, RefusalKind, UnknownRefusalKind};

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum HeldReason {
    #[error("Field `{0}` was removed from the file")]
    MissingField(String),
    #[error("`{0}` is set by Trail and can't be changed in the file")]
    Timestamp(&'static str),
    #[error("Moving a task by editing its project, kind, or parent isn't supported yet")]
    Placement,
    #[error("Renaming a project in its file isn't supported yet")]
    ProjectKey,
    #[error("Trail can't import changes to a conflict block yet")]
    ConflictBlock,
    #[error(transparent)]
    FieldName(#[from] InvalidFieldName),
    #[error("`{reference}` isn't a task reference")]
    TaskReference {
        reference: String,
        #[source]
        source: InvalidTaskRef,
    },
    #[error(transparent)]
    Resolve(#[from] ResolveError),
    #[error("Field `{0}` must name an identity")]
    IdentityValue(FieldName),
    #[error("No identity matches `{0}`")]
    UnknownIdentity(String),
    #[error("More than one identity matches `{0}`")]
    AmbiguousIdentity(String),
    #[error("Couldn't use the value of field `{field}`")]
    TaskField {
        field: FieldName,
        #[source]
        source: trail_task::FieldValueError,
    },
    #[error("Couldn't use the value of field `{field}`")]
    ProjectField {
        field: FieldName,
        #[source]
        source: trail_project::FieldValueError,
    },
    #[error(transparent)]
    Resolution(#[from] trail_task::Error),
    #[error("The body {0}")]
    Body(trail_task::Error),
}

#[derive(Clone, Copy)]
pub struct PageKeys<'a> {
    pub tasks: &'a BoardKeys<'a>,
    pub identities: &'a [IdentityKey<'a>],
}

pub struct IdentityKey<'a> {
    pub id: EntityId,
    pub name: Option<&'a str>,
    pub aliases: &'a [&'a str],
}

#[derive(Clone, Copy)]
pub enum PageKind {
    Task,
    Project,
}

pub struct PageContext<'a> {
    pub kind: PageKind,
    pub base: PageKeys<'a>,
    pub tip: PageKeys<'a>,
    pub alternate: Option<(&'a Page, PageKeys<'a>)>,
    pub vocabulary: &'a Vocabulary,
}

pub fn compare(
    edited: &Page,
    base: &Page,
    tip: &Page,
    context: &PageContext<'_>,
) -> Result<Vec<Assignment>, HeldReason> {
    let alternate = context.alternate.map(|(page, _)| page);
    let same_blocks = |other: &Page| {
        edited.blocks.len() == other.blocks.len()
            && other
                .blocks
                .iter()
                .all(|block| edited.blocks.contains(block))
    };
    if !same_blocks(base) && !alternate.is_some_and(same_blocks) {
        return Err(HeldReason::ConflictBlock);
    }
    match context.kind {
        PageKind::Task
            if changed(
                placement(edited),
                placement(base),
                placement(tip),
                alternate.map(placement),
            ) =>
        {
            return Err(HeldReason::Placement);
        }
        PageKind::Project
            if changed(
                value_at(edited, "key"),
                value_at(base, "key"),
                value_at(tip, "key"),
                alternate.map(|page| value_at(page, "key")),
            ) =>
        {
            return Err(HeldReason::ProjectKey);
        }
        _ => {}
    }
    for key in ["created_at", "updated_at"] {
        let current = edited.frontmatter.get(key);
        if current.is_none()
            || changed(
                current,
                base.frontmatter.get(key),
                tip.frontmatter.get(key),
                alternate.map(|page| page.frontmatter.get(key)),
            )
        {
            return Err(HeldReason::Timestamp(key));
        }
    }
    for (name, entry) in base.frontmatter.iter() {
        let key = name.as_str();
        if edited.frontmatter.get(key).is_none()
            && matches!(entry, Entry::Value(_))
            && alternate.is_none_or(|page| page.frontmatter.get(key).is_some())
            && key.parse::<FieldName>().is_ok()
        {
            return Err(HeldReason::MissingField(key.to_owned()));
        }
    }

    let mut edits = Vec::new();
    for (name, entry) in edited.frontmatter.iter() {
        let Entry::Value(value) = entry else { continue };
        let key = name.as_str();
        let old = value_at(base, key);
        let latest = value_at(tip, key);
        let alternate_value = alternate.map(|page| value_at(page, key));
        if !changed(value, old, latest, alternate_value) {
            continue;
        }
        let field: FieldName = key.parse()?;
        let value = if matches!(context.kind, PageKind::Task)
            && context.vocabulary.task_identity_fields().contains(&key)
        {
            if !matches!(value, Value::String(_) | Value::Null) {
                return Err(HeldReason::IdentityValue(field));
            }
            let edited = match (
                identity_id(value, context.base.identities),
                context.alternate,
            ) {
                (Err(HeldReason::UnknownIdentity(_)), Some((_, keys))) => {
                    identity_id(value, keys.identities)?
                }
                (id, _) => id?,
            };
            if !changed(
                Some(edited),
                identity_id(old, context.base.identities).ok(),
                identity_id(latest, context.tip.identities).ok(),
                context
                    .alternate
                    .map(|(page, keys)| identity_id(value_at(page, key), keys.identities).ok()),
            ) {
                continue;
            }
            edited.map_or(Value::Null, |id| Value::String(id.to_string()))
        } else {
            let normalized = match context.kind {
                PageKind::Task => trail_task::read_field(&field, value, context.vocabulary)
                    .map_err(|source| HeldReason::TaskField {
                        field: field.clone(),
                        source,
                    }),
                PageKind::Project => trail_project::read_field(&field, value, context.vocabulary)
                    .map_err(|source| HeldReason::ProjectField {
                        field: field.clone(),
                        source,
                    }),
            }?;
            if !changed(&normalized, old, latest, alternate_value) {
                continue;
            }
            normalized
        };
        edits.push(Assignment::Field { field, value });
    }
    if matches!(context.kind, PageKind::Task) {
        trail_task::check_resolution_change(
            context.vocabulary,
            |key| Some(value_at(tip, key)),
            edits.iter().filter_map(|edit| match edit {
                Assignment::Field { field, value } => Some((field, value)),
                _ => None,
            }),
        )?;
    }
    let file_relations = relations(edited, |peer| {
        resolve_task(
            [
                Some(context.base.tasks),
                context.alternate.map(|(_, keys)| keys.tasks),
                Some(context.tip.tasks),
            ]
            .into_iter()
            .flatten(),
            peer,
        )
    })?;
    let base_relations = relations(base, |peer| resolve_task([context.base.tasks], peer))?;
    let tip_relations = relations(tip, |peer| resolve_task([context.tip.tasks], peer))?;
    let alternate_relations = context
        .alternate
        .map(|(page, keys)| relations(page, |peer| resolve_task([keys.tasks], peer)))
        .transpose()?;
    for relation in file_relations.symmetric_difference(&base_relations) {
        let held = file_relations.contains(relation);
        if held != tip_relations.contains(relation)
            && alternate_relations
                .as_ref()
                .is_none_or(|relations| held != relations.contains(relation))
        {
            edits.push(Assignment::Relation {
                relation: relation.clone(),
                held,
            });
        }
    }
    if changed(
        &edited.body,
        &base.body,
        &tip.body,
        alternate.map(|page| &page.body),
    ) {
        let body = edited
            .body
            .parse::<trail_task::Body>()
            .map_err(HeldReason::Body)?;
        edits.push(Assignment::Body(body.as_str().to_owned()));
    }
    Ok(edits)
}

fn placement(page: &Page) -> [Option<&Entry>; 3] {
    ["project", "kind", "parent"].map(|key| page.frontmatter.get(key))
}

fn value_at<'a>(page: &'a Page, key: &str) -> &'a Value {
    match page.frontmatter.get(key) {
        Some(Entry::Value(value)) => value,
        _ => &Value::Null,
    }
}

fn relations(
    page: &Page,
    resolve: impl Fn(&str) -> Result<EntityId, HeldReason>,
) -> Result<BTreeSet<Relation>, HeldReason> {
    let mut relations = BTreeSet::new();
    for (name, entry) in page.frontmatter.iter() {
        let Entry::List(peers) = entry else { continue };
        let relation: RelationType = name.as_str().parse().expect("parsed relation name");
        for peer in peers {
            relations.insert(Relation {
                relation: relation.clone(),
                peer: resolve(peer)?,
            });
        }
    }
    Ok(relations)
}

fn resolve_task<'a>(
    keys: impl IntoIterator<Item = &'a BoardKeys<'a>>,
    input: &str,
) -> Result<EntityId, HeldReason> {
    if let Ok(id) = input.parse() {
        return Ok(id);
    }
    let reference = input.parse().map_err(|source| HeldReason::TaskReference {
        reference: input.to_owned(),
        source,
    })?;
    for keys in keys {
        match keys.resolve_task(&reference) {
            Err(ResolveError::NotFound(_)) => continue,
            result => return Ok(result?),
        }
    }
    Err(ResolveError::NotFound(input.to_owned()).into())
}

fn identity_id(value: &Value, keys: &[IdentityKey<'_>]) -> Result<Option<EntityId>, HeldReason> {
    let Value::String(label) = value else {
        return Ok(None);
    };
    if let Ok(id) = label.parse() {
        return Ok(Some(id));
    }
    let mut matches = keys.iter().filter(|key| {
        key.name == Some(label.as_str())
            || key.aliases.contains(&label.as_str())
            || label
                .strip_suffix(')')
                .and_then(|text| text.rsplit_once(" ("))
                .is_some_and(|(name, prefix)| {
                    !prefix.is_empty()
                        && key.name == Some(name)
                        && key.id.to_string().starts_with(prefix)
                })
    });
    match (matches.next(), matches.next()) {
        (Some(key), None) => Ok(Some(key.id)),
        (None, _) => Err(HeldReason::UnknownIdentity(label.clone())),
        _ => Err(HeldReason::AmbiguousIdentity(label.clone())),
    }
}

fn changed<T: PartialEq>(edited: T, base: T, tip: T, alternate: Option<T>) -> bool {
    edited != base && edited != tip && alternate.is_none_or(|value| edited != value)
}
