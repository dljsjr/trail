use std::collections::BTreeSet;

use trail_file_format::{BlockPart, ParsedFile, ParsedKind, Placement, TaskReference};
use trail_id::EntityId;
use trail_identity_labels::{Identities, Unresolved};
use trail_jcs::Value;
use trail_keys::{DisplayKeys, ResolveError, TaskRef, label_or_id};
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
    #[error("The reserved `UNASSIGNED` identity can't be the reporter")]
    UnassignedReporter,
    #[error("No identity matches `{}`", .0.escape_debug())]
    UnknownIdentity(String),
    #[error("No identity has the ID {0}")]
    UnknownIdentityId(EntityId),
    #[error("More than one identity matches `{}`", .name.escape_debug())]
    AmbiguousIdentity {
        name: String,
        candidates: Vec<String>,
    },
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

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum CompareError {
    #[error(transparent)]
    Refused(#[from] EditRefusal),
    #[error(transparent)]
    WrittenIdentity(#[from] WrittenIdentity),
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("Field `{field}` has an identity label that doesn't resolve: `{}`", .label.escape_debug())]
pub struct WrittenIdentity {
    field: FieldName,
    label: String,
}

/// A file as Trail writes it from one state of the store, and how that state
/// names tasks and identities.
pub struct Written<'a> {
    pub file: ParsedFile,
    pub tasks: DisplayKeys<'a>,
    pub identities: &'a Identities<'a>,
}

/// The changes that the hand edits of a file make. `base` is the file as
/// written from the state that the edited file was written from, and `tip` as
/// written from the current state.
pub fn compare(
    edited: &ParsedFile,
    base: &Written<'_>,
    tip: &Written<'_>,
    schema: &Schema,
) -> Result<Vec<Assignment>, CompareError> {
    let written = [base, tip];
    let replaced = replaced_blocks(edited, &base.file)?;
    refuse_fixed_changes(edited, written)?;
    let mut edits = Vec::new();
    for field in fields_to_compare(edited, &base.file, &replaced) {
        edits.extend(field_edit(field, edited, written, schema)?);
    }
    edits.extend(relation_edits(edited, written)?);
    let part = BlockPart::Body;
    let shown = written.map(|written| at(&written.file, &part, &written.file.body));
    if !has_part(edited, &part) && is_edit(&&edited.body, shown) {
        let body = edited
            .body
            .parse::<trail_task::Body>()
            .map_err(EditRefusal::Body)?;
        edits.push(Assignment::Body(body.as_str().to_owned()));
    }
    Ok(edits)
}

/// Refuses an edit of what no change can set: a task's placement, a project's
/// key, and the two times.
fn refuse_fixed_changes(
    edited: &ParsedFile,
    written: [&Written<'_>; 2],
) -> Result<(), EditRefusal> {
    match &edited.kind {
        ParsedKind::Task { .. } => {
            let shown = written.map(|written| Shown::Plain(placement(&written.file)));
            if is_edit(&placement(edited), shown) {
                return Err(EditRefusal::Placement);
            }
        }
        ParsedKind::Project => {
            let part = BlockPart::Field(fields::KEY);
            let shown = written
                .map(|written| at(&written.file, &part, written.file.fields.get(&fields::KEY)));
            if !has_part(edited, &part) && is_edit(&edited.fields.get(&fields::KEY), shown) {
                return Err(EditRefusal::ProjectKey);
            }
        }
    }
    check_time("created_at", edited, written, |file| {
        file.created_at.as_ref()
    })?;
    check_time("updated_at", edited, written, |file| {
        file.updated_at.as_ref()
    })
}

/// What a written file shows where a value goes.
enum Shown<T> {
    Plain(T),
    /// A conflict block stands in the value's place.
    Block,
}

fn at<T>(file: &ParsedFile, part: &BlockPart, value: T) -> Shown<T> {
    if has_part(file, part) {
        Shown::Block
    } else {
        Shown::Plain(value)
    }
}

/// Whether a value in an edited file is a hand edit: neither the base nor the
/// tip shows it. A block shows no value, so what replaced a removed block is an
/// edit unless the tip already shows it.
fn is_edit<T: PartialEq>(edited: &T, written: [Shown<T>; 2]) -> bool {
    !written
        .iter()
        .any(|shown| matches!(shown, Shown::Plain(value) if value == edited))
}

fn check_time(
    key: &'static str,
    edited: &ParsedFile,
    written: [&Written<'_>; 2],
    time: fn(&ParsedFile) -> Option<&Value>,
) -> Result<(), EditRefusal> {
    if is_edit(
        &time(edited),
        written.map(|written| Shown::Plain(time(&written.file))),
    ) {
        return Err(EditRefusal::Timestamp(key));
    }
    Ok(())
}

/// The change to `field`, if its edited value is a hand edit as the file
/// spells it and also as Trail stores it.
fn field_edit(
    field: FieldName,
    edited: &ParsedFile,
    written: [&Written<'_>; 2],
    schema: &Schema,
) -> Result<Option<Assignment>, CompareError> {
    let part = BlockPart::Field(field.clone());
    let shown = || written.map(|written| at(&written.file, &part, written.file.fields.get(&field)));
    let value = edited.fields.get(&field);
    // A value left as it was written isn't judged.
    if !is_edit(&value, shown()) {
        return Ok(None);
    }
    let (ty, value) = match &edited.kind {
        ParsedKind::Task { .. } => (
            EntityType::Task,
            trail_task::read_field(&field, value, schema).map_err(|source| {
                EditRefusal::TaskField {
                    field: field.clone(),
                    source,
                }
            })?,
        ),
        ParsedKind::Project => (
            EntityType::Project,
            trail_project::read_field(&field, value, schema).map_err(|source| {
                EditRefusal::ProjectField {
                    field: field.clone(),
                    source,
                }
            })?,
        ),
    };
    let value = if fields::is_identity_reference(ty, &field) {
        // Each file names identities as its own state does.
        let [base, _] = written;
        let id = identity_id(label(&field, value.as_ref())?, base.identities)?;
        if field == fields::REPORTER && id.is_some_and(|id| !fields::can_report_task(id)) {
            return Err(EditRefusal::UnassignedReporter.into());
        }
        let shown = |written: &Written<'_>| {
            written
                .file
                .fields
                .get(&field)
                .and_then(Value::as_str)
                .map(|label| {
                    written
                        .identities
                        .resolve(label)
                        .map_err(|_| WrittenIdentity {
                            field: field.clone(),
                            label: label.to_owned(),
                        })
                })
                .transpose()
                .map(|id| at(&written.file, &part, id))
        };
        let [base, tip] = written.map(shown);
        if !is_edit(&id, [base?, tip?]) {
            return Ok(None);
        }
        id.map(|id| Value::String(id.to_string()))
    } else {
        if !is_edit(&value.as_ref(), shown()) {
            return Ok(None);
        }
        value
    };
    Ok(Some(match value {
        Some(value) => Assignment::Field { field, value },
        None => Assignment::UnsetField(field),
    }))
}

/// The text of an identity reference.
fn label<'a>(field: &FieldName, value: Option<&'a Value>) -> Result<Option<&'a str>, EditRefusal> {
    value
        .map(|value| {
            value
                .as_str()
                .ok_or_else(|| EditRefusal::IdentityValue(field.clone()))
        })
        .transpose()
}

/// The relations that an edit adds or removes: each one is a value of its own,
/// present or not.
fn relation_edits(
    edited: &ParsedFile,
    [base, tip]: [&Written<'_>; 2],
) -> Result<Vec<Assignment>, EditRefusal> {
    // An edited reference can be a key that either state knows.
    let edited = relations(edited, [&base.tasks, &tip.tasks])?;
    let [base, tip] = [base, tip].map(|written| relations(&written.file, [&written.tasks]));
    let (base, tip) = (base?, tip?);
    Ok(edited
        .union(&base)
        .filter_map(|relation| {
            let present = edited.contains(relation);
            let shown = [&base, &tip].map(|written| Shown::Plain(written.contains(relation)));
            is_edit(&present, shown).then(|| Assignment::Relation {
                relation: relation.clone(),
                present,
            })
        })
        .collect())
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

fn relations<'k, const N: usize>(
    file: &ParsedFile,
    keys: [&DisplayKeys<'k>; N],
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
                peer: resolve_task(keys, peer)?,
            })
        })
        .collect()
}

fn resolve_task<'a, 'k: 'a>(
    keys: impl IntoIterator<Item = &'a DisplayKeys<'k>>,
    reference: &TaskReference,
) -> Result<EntityId, EditRefusal> {
    let full;
    let key = match reference {
        TaskReference::Id(id) => {
            full = TaskRef::from(*id);
            &full
        }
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
            Unresolved::UnknownId(id) => EditRefusal::UnknownIdentityId(id),
            Unresolved::Ambiguous(ids) => EditRefusal::AmbiguousIdentity {
                name: label.to_owned(),
                candidates: ids
                    .into_iter()
                    .map(|id| label_or_id(id, identities.label(id)))
                    .collect(),
            },
        })
}
