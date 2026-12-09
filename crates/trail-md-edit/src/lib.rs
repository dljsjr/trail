//! Find the changes in a task Markdown draft or report why Trail refuses it.

use std::collections::BTreeSet;

use trail_id::EntityId;
use trail_identity_labels::{Identities, Unresolved};
use trail_jcs::Value;
use trail_keys::{DisplayKeys, ResolveError, TaskRef, label_or_id};
use trail_op::EntityType;
use trail_payload::{Assignment, FieldName, Relation};
use trail_schema::{Schema, fields};
use trail_task_md::{Body, FieldLine, ParsedFile};

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum EditRefusal {
    #[error("`{0}` is set by Trail and can't be changed in the file")]
    Timestamp(&'static str),
    #[error("Moving a task by editing its project, kind, or parent isn't supported yet")]
    Placement,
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
    refuse_changed_blocks(edited, &base.file)?;
    refuse_fixed_changes(edited, written)?;
    let mut edits = Vec::new();
    let fields: BTreeSet<_> = edited
        .fields
        .keys()
        .chain(base.file.fields.keys())
        .collect();
    for field in fields {
        edits.extend(field_edit(field, edited, written, schema)?);
    }
    edits.extend(relation_edits(edited, written)?);
    if let Body::Plain(text) = &edited.body {
        let shown = written.map(|written| match &written.file.body {
            Body::Plain(body) => Shown::Plain(body),
            Body::Block(_) => Shown::Block,
        });
        if is_edit(&text, shown) {
            let body = text
                .parse::<trail_task::Body>()
                .map_err(EditRefusal::Body)?;
            edits.push(Assignment::Body(body.as_str().to_owned()));
        }
    }
    Ok(edits)
}

/// Refuses edits to placement and the two derived dates.
fn refuse_fixed_changes(
    edited: &ParsedFile,
    written: [&Written<'_>; 2],
) -> Result<(), EditRefusal> {
    let shown = written.map(|written| Shown::Plain(&written.file.placement));
    if is_edit(&&edited.placement, shown) {
        return Err(EditRefusal::Placement);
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

fn field_line<'a>(file: &'a ParsedFile, field: &FieldName) -> Shown<Option<&'a Value>> {
    match file.fields.get(field) {
        Some(FieldLine::Block(_)) => Shown::Block,
        Some(FieldLine::Plain(value)) => Shown::Plain(Some(value)),
        None => Shown::Plain(None),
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
    field: &FieldName,
    edited: &ParsedFile,
    written: [&Written<'_>; 2],
    schema: &Schema,
) -> Result<Option<Assignment>, CompareError> {
    let Shown::Plain(value) = field_line(edited, field) else {
        return Ok(None);
    };
    let shown = || written.map(|written| field_line(&written.file, field));
    // A value left as it was written isn't judged.
    if !is_edit(&value, shown()) {
        return Ok(None);
    }
    let value =
        trail_task::read_field(field, value, schema).map_err(|source| EditRefusal::TaskField {
            field: field.clone(),
            source,
        })?;
    let value = if fields::is_identity_reference(EntityType::Task, field) {
        // Each file names identities as its own state does.
        let [base, _] = written;
        let id = identity_id(label(field, value.as_ref())?, base.identities)?;
        if field == &fields::REPORTER && id.is_some_and(|id| !fields::can_report_task(id)) {
            return Err(EditRefusal::UnassignedReporter.into());
        }
        let shown = |written: &Written<'_>| match field_line(&written.file, field) {
            Shown::Block => Ok(Shown::Block),
            Shown::Plain(value) => value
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
                .map(Shown::Plain),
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
        Some(value) => Assignment::Field {
            field: field.clone(),
            value,
        },
        None => Assignment::UnsetField(field.clone()),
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

fn refuse_changed_blocks(edited: &ParsedFile, base: &ParsedFile) -> Result<(), EditRefusal> {
    let changed_field = edited.fields.iter().any(|(field, line)| {
        matches!(line, FieldLine::Block(_)) && base.fields.get(field) != Some(line)
    });
    let changed_body = matches!(edited.body, Body::Block(_)) && edited.body != base.body;
    if changed_field || changed_body {
        return Err(EditRefusal::ConflictBlock);
    }
    Ok(())
}

fn relations<'k, const N: usize>(
    file: &ParsedFile,
    keys: [&DisplayKeys<'k>; N],
) -> Result<BTreeSet<Relation>, EditRefusal> {
    file.relations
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
    reference: &TaskRef,
) -> Result<EntityId, EditRefusal> {
    for keys in keys {
        match keys.resolve_task(reference) {
            Err(ResolveError::NotFound(_)) => continue,
            result => return Ok(result?),
        }
    }
    Err(ResolveError::NotFound(reference.to_string()).into())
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
