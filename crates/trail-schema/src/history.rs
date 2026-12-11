use std::collections::BTreeMap;

use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_log::{Entry, Log};
use trail_op::{EntityType, OrderedRecords, Record, RecordOrderError};
use trail_payload::{ConflictPart, Create, FieldName, Part, Payload, RelationType, TaskLocation};

use crate::{
    Schema, UNASSIGNED,
    fields::{self, FieldSet, IdentityFields, ProjectFields, TaskData, TaskFields},
};

#[derive(Debug, thiserror::Error)]
pub enum LogError {
    #[error(transparent)]
    Structure(#[from] trail_log::Error),
    #[error("The reserved `UNASSIGNED` identity can't have a history")]
    ReservedEntity,
    #[error("Change {operation} names the reserved `UNASSIGNED` identity as its author")]
    ReservedAuthor { operation: OpId },
    #[error("Change {operation} names the reserved `UNASSIGNED` identity as a {kind}", kind = .kind.as_str())]
    ReservedReference { operation: OpId, kind: EntityType },
    #[error("Change {operation} refers to missing {kind} {target}", kind = .kind.as_str())]
    MissingReference {
        operation: OpId,
        kind: EntityType,
        target: EntityId,
    },
    #[error("Change {operation} refers to missing parent {target}")]
    MissingParent { operation: OpId, target: EntityId },
    #[error("Change {operation} names the reserved `UNASSIGNED` identity as a parent")]
    ReservedParent { operation: OpId },
    #[error("Change {operation} has invalid data")]
    InvalidOperation {
        operation: OpId,
        #[source]
        source: FieldError,
    },
}

impl From<RecordOrderError> for LogError {
    fn from(error: RecordOrderError) -> Self {
        Self::Structure(error.into())
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum FieldError {
    #[error("Unknown field `{0}`")]
    Unknown(FieldName),
    #[error("The initial value of field `{0}` is missing")]
    Missing(FieldName),
    #[error("Field `{0}` can't be unset")]
    Required(FieldName),
    #[error("Field `{field}` must be {expected}")]
    WrongForm {
        field: FieldName,
        expected: fields::Form,
    },
    #[error("Unknown relation type `{0}`")]
    UnknownRelation(RelationType),
}

/// A complete history with valid field values.
#[derive(Debug)]
pub struct History<F = ()> {
    log: Log,
    identities: IdentityValues,
    fields: F,
}

type IdentityValues = BTreeMap<OpId, Vec<(FieldName, EntityId)>>;

impl<F> History<F> {
    pub fn log(&self) -> &Log {
        &self.log
    }

    pub fn typed(&self) -> TypedLog<'_, F> {
        TypedLog(self)
    }

    /// The ID set by this operation's identity field, including `UNASSIGNED`.
    pub fn identity_value(&self, operation: OpId, field: &FieldName) -> Option<EntityId> {
        self.identities
            .get(&operation)?
            .iter()
            .find_map(|(name, id)| (name == field).then_some(*id))
    }

    fn without_fields(self) -> History {
        History {
            log: self.log,
            identities: self.identities,
            fields: (),
        }
    }

    /// Checks references in the newly appended suffix, not those already stored.
    pub fn check_written_references(
        &self,
        added: usize,
        mut contains: impl FnMut(EntityType, EntityId) -> bool,
    ) -> Result<(), LogError> {
        let entries = self.log.entries();
        for entry in entries.iter().skip(entries.len().saturating_sub(added)) {
            let record = entry.record();
            let operation = record.id();
            let check = |contains: &mut dyn FnMut(EntityType, EntityId) -> bool, kind, target| {
                if contains(kind, target) {
                    Ok(())
                } else {
                    Err(LogError::MissingReference {
                        operation,
                        kind,
                        target,
                    })
                }
            };
            if let Some(author) = record.operation().origin().author() {
                check(&mut contains, EntityType::Identity, author)?;
            }
            let destination = match entry.payload() {
                Payload::Create(create) => match &create.location {
                    Some(TaskLocation::Legacy(placement)) => {
                        check(&mut contains, EntityType::Project, placement.project)?;
                        if let Some(parent) = placement.parent {
                            check(&mut contains, EntityType::Task, parent)?;
                        }
                        None
                    }
                    Some(TaskLocation::Parent(parent)) => Some(*parent),
                    None => None,
                },
                Payload::Move(parent) => Some(*parent),
                // A removal can repair a reference to a missing task.
                Payload::AddRelation(relation) => {
                    check(&mut contains, EntityType::Task, relation.peer)?;
                    None
                }
                _ => None,
            };
            if let Some(target) = destination
                && !contains(EntityType::Task, target)
                && !contains(EntityType::Project, target)
            {
                return Err(LogError::MissingParent { operation, target });
            }
            for &(_, id) in self.identities.get(&operation).into_iter().flatten() {
                if id != UNASSIGNED {
                    check(&mut contains, EntityType::Identity, id)?;
                }
            }
        }
        Ok(())
    }
}

/// The checked fields and the structural history they came from.
pub struct TypedLog<'a, F>(&'a History<F>);

impl<'a, F> TypedLog<'a, F> {
    pub fn fields(&self) -> &'a F {
        &self.0.fields
    }

    pub fn log(&self) -> &'a Log {
        self.0.log()
    }

    pub fn identity_value(&self, operation: OpId, field: &FieldName) -> Option<EntityId> {
        self.0.identity_value(operation, field)
    }
}

struct EntryProof<'a> {
    operation: OpId,
    identities: &'a mut IdentityValues,
}

impl<'a> EntryProof<'a> {
    fn new(identities: &'a mut IdentityValues, record: &Record) -> Result<Self, LogError> {
        let operation = record.id();
        if record.operation().origin().author() == Some(UNASSIGNED) {
            return Err(LogError::ReservedAuthor { operation });
        }
        Ok(Self {
            operation,
            identities,
        })
    }

    fn reject_reserved(&self, kind: EntityType, target: EntityId) -> Result<(), LogError> {
        if target == UNASSIGNED {
            return Err(LogError::ReservedReference {
                operation: self.operation,
                kind,
            });
        }
        Ok(())
    }

    fn field_change<F: FieldSet>(
        &mut self,
        schema: &Schema,
        field: &FieldName,
        value: Option<&Value>,
    ) -> Result<F::Edit, FieldError> {
        let edit = F::read(schema, field, value)?;
        if let Some((field, id)) = F::identity(&edit) {
            self.identities
                .entry(self.operation)
                .or_default()
                .push((field, id));
        }
        Ok(edit)
    }

    fn create_fields<'field, F: FieldSet>(
        &mut self,
        schema: &Schema,
        fields: impl IntoIterator<Item = (&'field FieldName, &'field Value)>,
    ) -> Result<F, LogError> {
        F::create(
            fields
                .into_iter()
                .map(|(field, value)| self.field_change::<F>(schema, field, Some(value))),
        )
        .map_err(|source| self.invalid(source))
    }

    fn check_parent(&self, parent: EntityId) -> Result<(), LogError> {
        if parent == UNASSIGNED {
            Err(LogError::ReservedParent {
                operation: self.operation,
            })
        } else {
            Ok(())
        }
    }

    fn invalid(&self, source: FieldError) -> LogError {
        LogError::InvalidOperation {
            operation: self.operation,
            source,
        }
    }
}

impl Schema {
    pub fn read_log(
        &self,
        entity_type: EntityType,
        entity: EntityId,
        records: OrderedRecords,
    ) -> Result<History, LogError> {
        match entity_type {
            EntityType::Task => self
                .read_task_log(entity, records)
                .map(History::without_fields),
            EntityType::Project => self
                .read_project_log(entity, records)
                .map(History::without_fields),
            EntityType::Identity => self
                .read_identity_log(entity, records)
                .map(History::without_fields),
        }
    }

    pub fn read_project_log(
        &self,
        entity: EntityId,
        records: OrderedRecords,
    ) -> Result<History<ProjectFields>, LogError> {
        self.read_fields(EntityType::Project, entity, records)
    }

    pub fn read_identity_log(
        &self,
        entity: EntityId,
        records: OrderedRecords,
    ) -> Result<History<IdentityFields>, LogError> {
        self.read_fields(EntityType::Identity, entity, records)
    }

    fn read_fields<F: FieldSet>(
        &self,
        ty: EntityType,
        entity: EntityId,
        records: OrderedRecords,
    ) -> Result<History<F>, LogError> {
        check_entity(entity)?;
        let mut identities = IdentityValues::new();
        let (log, fields) = Log::at_with_create(ty, entity, records, |record, create| {
            EntryProof::new(&mut identities, record)?.create_fields(self, &create.fields)
        })?;
        let mut fields = fields?;
        self.check_changes(
            ty,
            log.entries().iter().skip(1),
            &mut fields,
            &mut identities,
        )?;
        Ok(History {
            log,
            identities,
            fields,
        })
    }

    pub fn read_task_log(
        &self,
        entity: EntityId,
        records: OrderedRecords,
    ) -> Result<History<TaskData>, LogError> {
        check_entity(entity)?;
        let mut identities = IdentityValues::new();
        let (log, checked_create) = Log::at_task(entity, records, |record, create| {
            self.task_create(create, EntryProof::new(&mut identities, record)?)
        })?;
        let mut task = checked_create?;
        if let Some(parent) = self.check_changes(
            EntityType::Task,
            log.entries().iter().skip(1),
            &mut task.fields,
            &mut identities,
        )? {
            task.parent = parent;
        }
        Ok(History {
            log,
            identities,
            fields: task,
        })
    }

    fn task_create(
        &self,
        create: &Create<TaskLocation>,
        mut proof: EntryProof<'_>,
    ) -> Result<TaskData, LogError> {
        match &create.location {
            TaskLocation::Legacy(placement) => {
                proof.reject_reserved(EntityType::Project, placement.project)?;
                if let Some(parent) = placement.parent {
                    proof.reject_reserved(EntityType::Task, parent)?;
                }
            }
            TaskLocation::Parent(parent) => proof.check_parent(*parent)?,
        }
        let legacy_kind = create
            .location
            .legacy_kind()
            .map(|kind| Value::String(kind.to_owned()));
        let kind_field = fields::KIND;
        let initial = create
            .fields
            .iter()
            .chain(legacy_kind.as_ref().map(|kind| (&kind_field, kind)));
        let fields = proof.create_fields::<TaskFields>(self, initial)?;
        Ok(TaskData {
            parent: create.location.parent(),
            fields,
        })
    }

    fn check_changes<'a, F: FieldSet>(
        &self,
        entity_type: EntityType,
        entries: impl Iterator<Item = &'a Entry>,
        fields: &mut F,
        identities: &mut IdentityValues,
    ) -> Result<Option<EntityId>, LogError> {
        let mut parent = None;
        for entry in entries {
            let mut proof = EntryProof::new(identities, entry.record())?;
            let (field, value) = match entry.payload() {
                Payload::SetField { field, value } => (field, Some(value)),
                Payload::UnsetField { field } => (field, None),
                Payload::Move(destination) => {
                    proof.check_parent(*destination)?;
                    parent = Some(*destination);
                    continue;
                }
                payload => {
                    self.check_parts(entity_type, payload, &proof)?;
                    continue;
                }
            };
            let edit = proof
                .field_change::<F>(self, field, value)
                .map_err(|source| proof.invalid(source))?;
            fields.apply(edit);
        }
        Ok(parent)
    }

    fn check_parts(
        &self,
        entity_type: EntityType,
        payload: &Payload,
        proof: &EntryProof<'_>,
    ) -> Result<(), LogError> {
        let fields = match payload {
            Payload::AddRelation(relation) | Payload::RemoveRelation(relation) => {
                self.check_relation(&relation.relation)
                    .map_err(|source| proof.invalid(source))?;
                return proof.reject_reserved(EntityType::Task, relation.peer);
            }
            Payload::Conflict(conflict) => match &conflict.part {
                ConflictPart::Body | ConflictPart::Parent => Ok(()),
                ConflictPart::Field(field) => known_field(entity_type, field).map(|_| ()),
            },
            Payload::Resolve(resolve) => {
                resolve
                    .targets
                    .iter()
                    .try_for_each(|target| match &target.part {
                        Part::Field(field) => known_field(entity_type, field).map(|_| ()),
                        Part::Relation(relation) => self.check_relation(&relation.relation),
                        Part::Body | Part::Parent => Ok(()),
                    })
            }
            // Field values are read separately. A body needs no schema check.
            Payload::Create(_)
            | Payload::SetField { .. }
            | Payload::UnsetField { .. }
            | Payload::SetBody(_)
            | Payload::Move(_) => Ok(()),
        };
        fields.map_err(|source| proof.invalid(source))
    }

    fn check_relation(&self, relation: &RelationType) -> Result<(), FieldError> {
        if self.relation_types().contains(relation) {
            Ok(())
        } else {
            Err(FieldError::UnknownRelation(relation.clone()))
        }
    }
}

fn check_entity(entity: EntityId) -> Result<(), LogError> {
    if entity == UNASSIGNED {
        Err(LogError::ReservedEntity)
    } else {
        Ok(())
    }
}

fn known_field(
    entity_type: EntityType,
    field: &FieldName,
) -> Result<&'static fields::Field, FieldError> {
    fields::find(entity_type, field.as_str()).ok_or_else(|| FieldError::Unknown(field.clone()))
}
