use std::collections::BTreeMap;

use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_log::{Entry, Log};
use trail_op::{EntityType, OrderedRecords, Record, RecordOrderError};
use trail_payload::{ConflictPart, Create, FieldName, Part, Payload, Placement, RelationType};

use crate::{
    Schema, UNASSIGNED,
    fields::{self, FieldSet, IdentityFields, ProjectFields, TaskData, TaskFields, TaskPlacement},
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
    #[error("Unknown task kind `{}`", .0.escape_debug())]
    UnknownKind(String),
    #[error("Unknown relation type `{0}`")]
    UnknownRelation(RelationType),
}

#[derive(Debug)]
struct Reference {
    operation: OpId,
    kind: EntityType,
    target: EntityId,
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
}

/// A history with valid field values. The named entities still need to exist
/// in the tree from which the history was read.
#[derive(Debug)]
pub struct CheckedLog<F = ()> {
    history: History<F>,
    references: Vec<Reference>,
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

impl<F> CheckedLog<F> {
    pub fn log(&self) -> &Log {
        self.history.log()
    }

    pub fn typed(&self) -> TypedLog<'_, F> {
        self.history.typed()
    }

    fn without_fields(self) -> CheckedLog {
        let History {
            log,
            identities,
            fields: _,
        } = self.history;
        CheckedLog {
            history: History {
                log,
                identities,
                fields: (),
            },
            references: self.references,
        }
    }

    pub fn into_history(self) -> History<F> {
        self.history
    }

    pub fn check_references(
        self,
        mut contains: impl FnMut(EntityType, EntityId) -> bool,
    ) -> Result<History<F>, LogError> {
        for Reference {
            operation,
            kind,
            target,
        } in self.references
        {
            if !contains(kind, target) {
                return Err(LogError::MissingReference {
                    operation,
                    kind,
                    target,
                });
            }
        }
        Ok(self.history)
    }
}

#[derive(Default)]
struct Checks {
    references: Vec<Reference>,
    identities: IdentityValues,
}

impl Checks {
    fn entry(&mut self, record: &Record) -> Result<EntryProof<'_>, LogError> {
        let operation = record.id();
        let mut proof = EntryProof {
            operation,
            references: &mut self.references,
            identities: &mut self.identities,
        };
        if let Some(author) = record.operation().origin().author() {
            if author == UNASSIGNED {
                return Err(LogError::ReservedAuthor { operation });
            }
            proof.reference(EntityType::Identity, author);
        }
        Ok(proof)
    }

    fn finish<F>(self, log: Log, fields: F) -> CheckedLog<F> {
        CheckedLog {
            history: History {
                log,
                identities: self.identities,
                fields,
            },
            references: self.references,
        }
    }
}

struct EntryProof<'a> {
    operation: OpId,
    references: &'a mut Vec<Reference>,
    identities: &'a mut IdentityValues,
}

impl EntryProof<'_> {
    fn reference(&mut self, kind: EntityType, target: EntityId) {
        self.references.push(Reference {
            operation: self.operation,
            kind,
            target,
        });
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

    fn identity(&mut self, name: &FieldName, id: EntityId) {
        self.identities
            .entry(self.operation)
            .or_default()
            .push((name.clone(), id));
        if id != UNASSIGNED {
            self.reference(EntityType::Identity, id);
        }
    }

    fn field_change<F: FieldSet>(
        &mut self,
        schema: &Schema,
        field: &FieldName,
        value: Option<&Value>,
    ) -> Result<F::Edit, FieldError> {
        let edit = F::read(schema, field, value)?;
        if let Some((field, id)) = F::identity(&edit) {
            self.identity(&field, id);
        }
        Ok(edit)
    }

    fn create_fields<F: FieldSet>(
        &mut self,
        schema: &Schema,
        fields: &BTreeMap<FieldName, Value>,
    ) -> Result<F, LogError> {
        F::create(
            fields
                .iter()
                .map(|(field, value)| self.field_change::<F>(schema, field, Some(value))),
        )
        .map_err(|source| self.invalid(source))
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
    ) -> Result<CheckedLog, LogError> {
        match entity_type {
            EntityType::Task => self
                .read_task_log(entity, records)
                .map(CheckedLog::without_fields),
            EntityType::Project => self
                .read_project_log(entity, records)
                .map(CheckedLog::without_fields),
            EntityType::Identity => self
                .read_identity_log(entity, records)
                .map(CheckedLog::without_fields),
        }
    }

    pub fn read_project_log(
        &self,
        entity: EntityId,
        records: OrderedRecords,
    ) -> Result<CheckedLog<ProjectFields>, LogError> {
        self.read_fields(EntityType::Project, entity, records)
    }

    pub fn read_identity_log(
        &self,
        entity: EntityId,
        records: OrderedRecords,
    ) -> Result<CheckedLog<IdentityFields>, LogError> {
        self.read_fields(EntityType::Identity, entity, records)
    }

    fn read_fields<F: FieldSet>(
        &self,
        ty: EntityType,
        entity: EntityId,
        records: OrderedRecords,
    ) -> Result<CheckedLog<F>, LogError> {
        check_entity(entity)?;
        let mut checks = Checks::default();
        let (log, fields) = Log::at_with_create(ty, entity, records, |record, create| {
            checks.entry(record)?.create_fields(self, &create.fields)
        })?;
        let mut fields = fields?;
        self.check_changes(ty, log.entries().iter().skip(1), &mut fields, &mut checks)?;
        Ok(checks.finish(log, fields))
    }

    pub fn read_task_log(
        &self,
        entity: EntityId,
        records: OrderedRecords,
    ) -> Result<CheckedLog<TaskData>, LogError> {
        check_entity(entity)?;
        let mut checks = Checks::default();
        let (log, checked_create) = Log::at_task(entity, records, |record, create| {
            self.task_create(create, checks.entry(record)?)
        })?;
        let mut task = checked_create?;
        self.check_changes(
            EntityType::Task,
            log.entries().iter().skip(1),
            &mut task.fields,
            &mut checks,
        )?;
        Ok(checks.finish(log, task))
    }

    /// Checks only the additions to a task read with this schema. The
    /// candidate tree must keep every entity in the base tree.
    pub fn append_log(
        &self,
        base: &History<TaskData>,
        added: OrderedRecords,
    ) -> Result<CheckedLog<TaskData>, LogError> {
        let log = base.log().appended(added)?;
        let mut task = base.fields.clone();
        let mut checks = Checks {
            identities: base.identities.clone(),
            ..Checks::default()
        };
        self.check_changes(
            EntityType::Task,
            log.entries().iter().skip(base.log().entries().len()),
            &mut task.fields,
            &mut checks,
        )?;
        Ok(checks.finish(log, task))
    }

    fn task_create(
        &self,
        create: &Create<Placement>,
        mut proof: EntryProof<'_>,
    ) -> Result<TaskData, LogError> {
        let placement = &create.placement;
        let kind = self
            .stored_task_kind(&placement.kind)
            .cloned()
            .ok_or_else(|| proof.invalid(FieldError::UnknownKind(placement.kind.clone())))?;
        proof.reject_reserved(EntityType::Project, placement.project)?;
        proof.reference(EntityType::Project, placement.project);
        if let Some(parent) = placement.parent {
            proof.reject_reserved(EntityType::Task, parent)?;
            proof.reference(EntityType::Task, parent);
        }
        let fields = proof.create_fields::<TaskFields>(self, &create.fields)?;
        Ok(TaskData {
            placement: TaskPlacement {
                project: placement.project,
                kind,
                parent: placement.parent,
            },
            fields,
        })
    }

    fn check_changes<'a, F: FieldSet>(
        &self,
        entity_type: EntityType,
        entries: impl Iterator<Item = &'a Entry>,
        fields: &mut F,
        checks: &mut Checks,
    ) -> Result<(), LogError> {
        for entry in entries {
            let mut proof = checks.entry(entry.record())?;
            let (field, value) = match entry.payload() {
                Payload::SetField { field, value } => (field, Some(value)),
                Payload::UnsetField { field } => (field, None),
                payload => {
                    self.check_parts(entity_type, payload, &mut proof)?;
                    continue;
                }
            };
            let edit = proof
                .field_change::<F>(self, field, value)
                .map_err(|source| proof.invalid(source))?;
            fields.apply(edit);
        }
        Ok(())
    }

    fn check_parts(
        &self,
        entity_type: EntityType,
        payload: &Payload,
        proof: &mut EntryProof<'_>,
    ) -> Result<(), LogError> {
        let fields = match payload {
            Payload::AddRelation(relation) | Payload::RemoveRelation(relation) => {
                self.check_relation(&relation.relation)
                    .map_err(|source| proof.invalid(source))?;
                proof.reject_reserved(EntityType::Task, relation.peer)?;
                // A removal can repair a reference to a missing task.
                if matches!(payload, Payload::AddRelation(_)) {
                    proof.reference(EntityType::Task, relation.peer);
                }
                return Ok(());
            }
            Payload::Conflict(conflict) => match &conflict.part {
                ConflictPart::Body => Ok(()),
                ConflictPart::Field(field) => known_field(entity_type, field).map(|_| ()),
            },
            Payload::Resolve(resolve) => {
                resolve
                    .targets
                    .iter()
                    .try_for_each(|target| match &target.part {
                        Part::Field(field) => known_field(entity_type, field).map(|_| ()),
                        Part::Relation(relation) => self.check_relation(&relation.relation),
                        Part::Body => Ok(()),
                    })
            }
            // Field values are read separately. A body needs no schema check.
            Payload::Create(_)
            | Payload::SetField { .. }
            | Payload::UnsetField { .. }
            | Payload::SetBody(_) => Ok(()),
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
