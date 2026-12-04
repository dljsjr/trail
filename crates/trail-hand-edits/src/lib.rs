use std::collections::BTreeSet;

use trail_file_format::{BlockPart, ParsedFile, ParsedKind, Placement, TaskReference};
use trail_id::EntityId;
use trail_identity_labels::{Identities, Unresolved};
use trail_jcs::Value;
use trail_keys::{DisplayKeys, ResolveError};
use trail_op::EntityType;
use trail_payload::{Assignment, FieldName, Relation};
use trail_schema::{Schema, fields};

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum EditRefusal {
    #[error("`{0}` is set by Trail and can't be changed in the file")]
    Timestamp(&'static str),
    #[error("Moving a task by editing its project, kind, or parent isn't supported yet")]
    Placement,
    #[error("Renaming a project in its file isn't supported yet")]
    ProjectKey,
    #[error("A conflict block was added or edited without removing its markers")]
    ConflictBlock,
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
pub struct FileKeys<'a> {
    pub tasks: &'a DisplayKeys<'a>,
    pub identities: &'a Identities<'a>,
}

pub struct FileContext<'a> {
    pub base: FileKeys<'a>,
    pub tip: FileKeys<'a>,
    pub schema: &'a Schema,
}

#[derive(Debug, Default, PartialEq)]
pub struct ImportPlan {
    pub assignments: Vec<Assignment>,
    pub replacements: Vec<Assignment>,
}

pub fn compare(
    edited: &ParsedFile,
    base: &ParsedFile,
    tip: &ParsedFile,
    context: &FileContext<'_>,
) -> Result<ImportPlan, EditRefusal> {
    let replaced = replaced_blocks(edited, base)?;
    let ty = match &edited.kind {
        ParsedKind::Task { .. } => {
            if changed(placement(edited), placement(base), placement(tip)) {
                return Err(EditRefusal::Placement);
            }
            EntityType::Task
        }
        ParsedKind::Project => {
            let part = BlockPart::Field(fields::KEY);
            let [edited, base, tip] = [edited, base, tip].map(|file| file.fields.get(&fields::KEY));
            if replaced.contains(&part) || changed(edited, base, tip) {
                return Err(EditRefusal::ProjectKey);
            }
            EntityType::Project
        }
    };
    let files = [edited, base, tip];
    check_time("created_at", files.map(|file| file.created_at.as_ref()))?;
    check_time("updated_at", files.map(|file| file.updated_at.as_ref()))?;

    let mut plan = ImportPlan::default();
    for field in fields_to_compare(edited, base, &replaced) {
        let value = edited.fields.get(&field);
        let part = BlockPart::Field(field.clone());
        let replacement = replaced.contains(&part);
        let known = [
            Some((base, context.base)),
            (!replacement).then_some((tip, context.tip)),
        ]
        .map(|prior| {
            prior
                .filter(|(file, _)| !has_part(file, &part))
                .map(|(file, keys)| (file.fields.get(&field), keys))
        });
        if known.iter().flatten().any(|(known, _)| value == *known) {
            continue;
        }
        let value = match &edited.kind {
            ParsedKind::Task { .. } => trail_task::read_field(&field, value, context.schema)
                .map_err(|source| EditRefusal::TaskField {
                    field: field.clone(),
                    source,
                }),
            ParsedKind::Project => trail_project::read_field(&field, value, context.schema)
                .map_err(|source| EditRefusal::ProjectField {
                    field: field.clone(),
                    source,
                }),
        }?;
        let value = if fields::is_identity_reference(ty, &field) {
            let label = value
                .as_ref()
                .map(|value| {
                    value
                        .as_str()
                        .ok_or_else(|| EditRefusal::IdentityValue(field.clone()))
                })
                .transpose()?;
            let edited = identity_id(label, context.base.identities)?;
            if known.iter().flatten().any(|(known, keys)| {
                identity_id(known.and_then(Value::as_str), keys.identities).ok() == Some(edited)
            }) {
                continue;
            }
            edited.map(|id| Value::String(id.to_string()))
        } else {
            if known
                .iter()
                .flatten()
                .any(|(known, _)| value.as_ref() == *known)
            {
                continue;
            }
            value
        };
        let assignment = match value {
            Some(value) => Assignment::Field { field, value },
            None => Assignment::UnsetField(field),
        };
        if replacement {
            plan.replacements.push(assignment);
        } else {
            plan.assignments.push(assignment);
        }
    }
    let file_relations = relations(edited, |peer| {
        resolve_task([context.base.tasks, context.tip.tasks], peer)
    })?;
    let base_relations = relations(base, |peer| resolve_task([context.base.tasks], peer))?;
    let tip_relations = relations(tip, |peer| resolve_task([context.tip.tasks], peer))?;
    for relation in file_relations.symmetric_difference(&base_relations) {
        let held = file_relations.contains(relation);
        if held != tip_relations.contains(relation) {
            plan.assignments.push(Assignment::Relation {
                relation: relation.clone(),
                held,
            });
        }
    }
    let body_replaced = replaced.contains(&BlockPart::Body);
    let body_unchanged = [Some(base), (!body_replaced).then_some(tip)]
        .into_iter()
        .flatten()
        .any(|file| !has_part(file, &BlockPart::Body) && edited.body == file.body);
    if !has_part(edited, &BlockPart::Body) && !body_unchanged {
        let body = edited
            .body
            .parse::<trail_task::Body>()
            .map_err(EditRefusal::Body)?;
        let edits = if body_replaced {
            &mut plan.replacements
        } else {
            &mut plan.assignments
        };
        edits.push(Assignment::Body(body.as_str().to_owned()));
    }
    Ok(plan)
}

/// Refuses a time that the edited file lost or changed.
fn check_time(
    key: &'static str,
    [edited, base, tip]: [Option<&Value>; 3],
) -> Result<(), EditRefusal> {
    if edited.is_none() || changed(edited, base, tip) {
        return Err(EditRefusal::Timestamp(key));
    }
    Ok(())
}

fn has_part(file: &ParsedFile, part: &BlockPart) -> bool {
    file.blocks.iter().any(|block| &block.part == part)
}

/// The fields that an edit can change: those with a line in the edited file,
/// and those that lost the line or the conflict block they had.
fn fields_to_compare(
    edited: &ParsedFile,
    base: &ParsedFile,
    replaced: &BTreeSet<&BlockPart>,
) -> BTreeSet<FieldName> {
    let blocks = replaced.iter().filter_map(|part| match part {
        BlockPart::Field(name) => Some(name),
        BlockPart::Body => None,
    });
    edited
        .fields
        .keys()
        .chain(base.fields.keys())
        .chain(blocks)
        .cloned()
        .collect()
}

fn replaced_blocks<'a>(
    edited: &ParsedFile,
    base: &'a ParsedFile,
) -> Result<BTreeSet<&'a BlockPart>, EditRefusal> {
    let mut kept = BTreeSet::new();
    for block in &edited.blocks {
        if !kept.insert(&block.part) || !base.blocks.contains(block) {
            return Err(EditRefusal::ConflictBlock);
        }
    }
    let mut replaced = BTreeSet::new();
    for block in &base.blocks {
        if !kept.contains(&block.part) {
            replaced.insert(&block.part);
        }
    }
    Ok(replaced)
}

fn placement(file: &ParsedFile) -> Option<&Placement> {
    match &file.kind {
        ParsedKind::Task { placement, .. } => Some(placement),
        ParsedKind::Project => None,
    }
}

fn relations(
    file: &ParsedFile,
    resolve: impl Fn(&TaskReference) -> Result<EntityId, EditRefusal>,
) -> Result<BTreeSet<Relation>, EditRefusal> {
    let ParsedKind::Task { relations, .. } = &file.kind else {
        return Ok(BTreeSet::new());
    };
    relations
        .iter()
        .flat_map(|(relation, peers)| peers.iter().map(move |peer| (relation, peer)))
        .map(|(relation, peer)| {
            Ok(Relation {
                relation: relation.clone(),
                peer: resolve(peer)?,
            })
        })
        .collect()
}

fn resolve_task<'a>(
    keys: impl IntoIterator<Item = &'a DisplayKeys<'a>>,
    reference: &TaskReference,
) -> Result<EntityId, EditRefusal> {
    let key = match reference {
        TaskReference::Id(id) => return Ok(*id),
        TaskReference::Key(key) => key,
    };
    for keys in keys {
        match keys.resolve_task(key) {
            Err(ResolveError::NotFound(_)) => continue,
            result => return Ok(result?),
        }
    }
    Err(ResolveError::NotFound(key.to_string()).into())
}

fn identity_id(
    label: Option<&str>,
    identities: &Identities<'_>,
) -> Result<Option<EntityId>, EditRefusal> {
    let Some(label) = label else {
        return Ok(None);
    };
    identities
        .resolve(label)
        .map(Some)
        .map_err(|unresolved| match unresolved {
            Unresolved::Unknown => EditRefusal::UnknownIdentity(label.to_owned()),
            Unresolved::Ambiguous => EditRefusal::AmbiguousIdentity(label.to_owned()),
        })
}

fn changed<T: PartialEq>(edited: T, base: T, tip: T) -> bool {
    edited != base && edited != tip
}
