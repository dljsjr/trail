//! Find the changes in a task Markdown draft or report why Trail refuses it.

use std::collections::BTreeSet;

use trail_id::EntityId;
use trail_identity_labels::{Identities, LookupRefusal};
use trail_jcs::Value;
use trail_keys::{ResolveError, TaskRef};
use trail_op::{EntityType, Timestamp};
use trail_payload::{Assignment, FieldName, Relation};
use trail_rules::Destination;
use trail_schema::{Schema, TaskResolution, TaskStatus, fields};
use trail_task::{ReadField, ResolutionChange};
use trail_task_md::{
    BlockValues, Body, FieldLine, ParsedFile, ProjectReference, TaskFile, WrittenValue,
    written_body,
};

mod location;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum EditRefusal {
    #[error("`{0}` is set by Trail and can't be changed in the file")]
    Timestamp(&'static str),
    #[error("`kind` is set by Trail and can't be changed in the file")]
    Kind,
    #[error("Can't change `project` while the file names a parent task")]
    DerivedProject,
    #[error("The file needs a `project` line when it doesn't name a parent task")]
    ProjectRequired,
    #[error("A conflict block was added or edited without removing its markers")]
    ConflictBlock,
    #[error(transparent)]
    Resolve(#[from] ResolveError),
    #[error("Field `{0}` must name an identity")]
    IdentityValue(FieldName),
    #[error("The reserved `UNASSIGNED` identity can't be the reporter")]
    UnassignedReporter,
    #[error(transparent)]
    Identity(#[from] LookupRefusal),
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

#[derive(Debug)]
pub struct DraftEdits {
    changes: Vec<DraftChange>,
    destination: Option<Destination>,
}

impl DraftEdits {
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.destination.is_none()
    }

    pub fn destination(&self) -> Option<Destination> {
        self.destination
    }

    pub fn assignments(
        self,
        schema: &Schema,
        status: &TaskStatus,
        resolution: Option<&TaskResolution>,
    ) -> Result<Vec<Assignment>, EditRefusal> {
        let mut requested_status = None;
        let mut requested_resolution = ResolutionChange::Keep;
        for change in &self.changes {
            match change {
                DraftChange::Status(value) => requested_status = Some(value),
                DraftChange::Resolution(Some(value)) => {
                    requested_resolution = ResolutionChange::Set(value)
                }
                DraftChange::Resolution(None) => requested_resolution = ResolutionChange::Clear,
                DraftChange::Assign(_) => {}
            }
        }
        let clear = trail_task::plan_resolution_change(
            schema,
            status,
            resolution,
            requested_status,
            requested_resolution,
        )?;
        Ok(clear
            .into_iter()
            .chain(self.changes.into_iter().map(Assignment::from))
            .collect())
    }
}

#[derive(Debug)]
enum DraftChange {
    Status(TaskStatus),
    Resolution(Option<TaskResolution>),
    Assign(Assignment),
}

impl From<DraftChange> for Assignment {
    fn from(change: DraftChange) -> Self {
        let set = |field, word: &str| Assignment::Field {
            field,
            value: Value::String(word.into()),
        };
        match change {
            DraftChange::Status(status) => set(fields::STATUS, status.as_str()),
            DraftChange::Resolution(Some(resolution)) => {
                set(fields::RESOLUTION, resolution.as_str())
            }
            DraftChange::Resolution(None) => Self::UnsetField(fields::RESOLUTION),
            DraftChange::Assign(assignment) => assignment,
        }
    }
}

/// Edits differ from both the starting document and the current task.
pub fn compare<E: From<EditRefusal>>(
    edited: &ParsedFile,
    base: &TaskFile,
    tip: &TaskFile,
    resolve_task: impl Fn(&TaskRef) -> Result<EntityId, E>,
    resolve_project: impl Fn(&ProjectReference) -> Result<EntityId, E>,
    identities: &Identities<'_>,
    schema: &Schema,
) -> Result<DraftEdits, E> {
    let written = [base, tip];
    refuse_changed_blocks(edited, base)?;
    refuse_fixed_changes(edited, written)?;
    let destination = location::compare(
        &edited.location,
        written.map(|file| &file.location),
        &resolve_task,
        resolve_project,
    )?;
    let mut edits = Vec::new();
    let names: BTreeSet<_> = edited.fields.keys().chain(base.fields.keys()).collect();
    for field in names {
        let value = match edited.fields.get(field) {
            Some(FieldLine::Plain(value)) => Some(value),
            Some(FieldLine::Block(_)) => continue,
            None => None,
        };
        let shown = written.map(|file| file.fields.get(field));
        edits.extend(field_edit(field, value, shown, identities, schema)?);
    }
    edits.extend(relation_edits(edited, written, resolve_task)?);
    if let Body::Plain(text) = &edited.body
        && !written
            .iter()
            .any(|file| file.body_block.is_none() && text == written_body(&file.body).as_ref())
    {
        let body = text
            .parse::<trail_task::Body>()
            .map_err(EditRefusal::Body)?;
        edits.push(DraftChange::Assign(Assignment::Body(
            body.as_str().to_owned(),
        )));
    }
    Ok(DraftEdits {
        changes: edits,
        destination,
    })
}

fn refuse_fixed_changes(edited: &ParsedFile, written: [&TaskFile; 2]) -> Result<(), EditRefusal> {
    if !written
        .iter()
        .any(|file| edited.kind.as_ref() == Some(&file.kind))
    {
        return Err(EditRefusal::Kind);
    }
    let matches_time = |value: Option<&Value>, time: fn(&TaskFile) -> Timestamp| {
        value
            .and_then(Value::as_str)
            .is_some_and(|value| written.iter().any(|file| time(file).to_string() == value))
    };
    if !matches_time(edited.created_at.as_ref(), |file| file.created_at) {
        return Err(EditRefusal::Timestamp("created_at"));
    }
    if !matches_time(edited.updated_at.as_ref(), |file| file.updated_at) {
        return Err(EditRefusal::Timestamp("updated_at"));
    }
    Ok(())
}

fn field_edit(
    field: &FieldName,
    value: Option<&Value>,
    shown: [Option<&FieldLine<WrittenValue>>; 2],
    identities: &Identities<'_>,
    schema: &Schema,
) -> Result<Option<DraftChange>, EditRefusal> {
    let already_shown = |matches_plain: &dyn Fn(&WrittenValue) -> bool, absent| {
        shown.into_iter().any(|line| match line {
            Some(FieldLine::Plain(written)) => matches_plain(written),
            Some(FieldLine::Block(_)) => false,
            None => absent,
        })
    };
    // A value left as written is not judged, even if that name changed meaning.
    if already_shown(
        &|written| value.is_some_and(|value| matches_value(value, written)),
        value.is_none(),
    ) {
        return Ok(None);
    }
    let value =
        trail_task::read_field(field, value, schema).map_err(|source| EditRefusal::TaskField {
            field: field.clone(),
            source,
        })?;
    let assignment = |value| {
        DraftChange::Assign(Assignment::Field {
            field: field.clone(),
            value,
        })
    };
    if fields::is_identity_reference(EntityType::Task, field) {
        let Some(ReadField::Json(Value::String(label))) = value else {
            return Err(EditRefusal::IdentityValue(field.clone()));
        };
        let id = identities.resolve(&label)?;
        if field == &fields::REPORTER && !fields::can_report_task(id) {
            return Err(EditRefusal::UnassignedReporter);
        }
        if already_shown(
            &|written| matches!(written, WrittenValue::Identity(reference) if reference.id == id),
            false,
        ) {
            return Ok(None);
        }
        return Ok(Some(assignment(Value::String(id.to_string()))));
    }
    if already_shown(
        &|written| {
            value
                .as_ref()
                .is_some_and(|value| matches_normalized(value, written))
        },
        value.is_none(),
    ) {
        return Ok(None);
    }
    Ok(Some(match value {
        Some(ReadField::Status(status)) => DraftChange::Status(status),
        Some(ReadField::Resolution(resolution)) => DraftChange::Resolution(Some(resolution)),
        Some(ReadField::Json(value)) => assignment(value),
        None if field == &fields::RESOLUTION => DraftChange::Resolution(None),
        None => DraftChange::Assign(Assignment::UnsetField(field.clone())),
    }))
}

fn matches_normalized(value: &ReadField, written: &WrittenValue) -> bool {
    match (value, written) {
        (ReadField::Status(a), WrittenValue::Status(b)) => a == b,
        (ReadField::Resolution(a), WrittenValue::Resolution(b)) => a == b,
        (ReadField::Json(value), written) => matches_value(value, written),
        _ => false,
    }
}

fn matches_value(value: &Value, written: &WrittenValue) -> bool {
    match written {
        WrittenValue::Json(written) => value == written,
        WrittenValue::Identity(reference) => value.as_str() == Some(&reference.spelling),
        WrittenValue::Status(word) => value.as_str() == Some(word.as_str()),
        WrittenValue::Resolution(word) => value.as_str() == Some(word.as_str()),
    }
}

fn relation_edits<E>(
    edited: &ParsedFile,
    written: [&TaskFile; 2],
    resolve: impl Fn(&TaskRef) -> Result<EntityId, E>,
) -> Result<Vec<DraftChange>, E> {
    let edited: BTreeSet<_> = edited
        .relations
        .iter()
        .flat_map(|(relation, peers)| peers.iter().map(move |peer| (relation, peer)))
        .map(|(relation, peer)| {
            // A spelling left as written still denotes that peer, even if
            // the same spelling now resolves differently.
            let shown = written.iter().find_map(|file| {
                file.relations
                    .get(relation)?
                    .iter()
                    .find(|shown| shown.spelling == peer.as_str())
            });
            Ok(Relation {
                relation: relation.clone(),
                peer: shown.map_or_else(|| resolve(peer), |shown| Ok(shown.id))?,
            })
        })
        .collect::<Result<_, E>>()?;
    let [base, tip] = written.map(|file| {
        file.relations
            .iter()
            .flat_map(|(relation, peers)| {
                peers.iter().map(move |peer| Relation {
                    relation: relation.clone(),
                    peer: peer.id,
                })
            })
            .collect::<BTreeSet<_>>()
    });
    Ok(edited
        .union(&base)
        .filter_map(|relation| {
            let present = edited.contains(relation);
            (present != base.contains(relation) && present != tip.contains(relation)).then(|| {
                DraftChange::Assign(Assignment::Relation {
                    relation: relation.clone(),
                    present,
                })
            })
        })
        .collect())
}

fn refuse_changed_blocks(edited: &ParsedFile, base: &TaskFile) -> Result<(), EditRefusal> {
    let same_field = |draft: &Option<Value>, base: &Option<WrittenValue>| match (draft, base) {
        (Some(draft), Some(base)) => matches_value(draft, base),
        (None, None) => true,
        _ => false,
    };
    for (field, line) in &edited.fields {
        if let FieldLine::Block(draft) = line
            && !matches!(base.fields.get(field), Some(FieldLine::Block(base)) if same_block(draft, base, same_field))
        {
            return Err(EditRefusal::ConflictBlock);
        }
    }
    if let Body::Block(draft) = &edited.body
        && !base.body_block.as_ref().is_some_and(|base| {
            same_block(draft, base, |draft, base| {
                draft == written_body(base).as_ref()
            })
        })
    {
        return Err(EditRefusal::ConflictBlock);
    }
    Ok(())
}

fn same_block<D, W>(
    draft: &BlockValues<D>,
    written: &BlockValues<W>,
    same: impl Fn(&D, &W) -> bool,
) -> bool {
    same(&draft.base, &written.base)
        && draft.sides.rest.len() == written.sides.rest.len()
        && draft
            .sides
            .iter()
            .zip(written.sides.iter())
            .all(|(draft, written)| same(draft, written))
}
