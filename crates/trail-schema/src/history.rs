use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_log::Log;
use trail_op::{EntityType, OrderedRecords, Record, RecordOrderError};
use trail_payload::{ConflictPart, FieldName, Part, Payload, RelationType};

use crate::{Schema, UNASSIGNED, fields};

#[derive(Debug, thiserror::Error)]
pub enum LogError {
    #[error(transparent)]
    Structure(#[from] trail_log::Error),
    #[error("The reserved `UNASSIGNED` identity can't have a history")]
    ReservedEntity,
    #[error("Change {operation} names the reserved `UNASSIGNED` identity as its author")]
    ReservedAuthor { operation: OpId },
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

/// A history with valid field values. The named entities still need to exist
/// in the tree from which the history was read.
#[derive(Debug)]
pub struct CheckedLog {
    log: Log,
    identity_fields: Vec<(OpId, EntityId)>,
}

impl CheckedLog {
    pub fn log(&self) -> &Log {
        &self.log
    }

    pub fn check_references(
        self,
        contains: impl Fn(EntityType, EntityId) -> bool,
    ) -> Result<Log, LogError> {
        let mut identity_fields = self.identity_fields.into_iter().peekable();
        for entry in self.log.entries() {
            let operation = entry.record().id();
            let check = |kind, target| {
                contains(kind, target)
                    .then_some(())
                    .ok_or(LogError::MissingReference {
                        operation,
                        kind,
                        target,
                    })
            };
            if let Some(author) = entry.record().operation().origin().author() {
                check(EntityType::Identity, author)?;
            }
            match entry.payload() {
                Payload::Create(create) => {
                    if let Some(placement) = &create.placement {
                        check(EntityType::Project, placement.project)?;
                        if let Some(parent) = placement.parent {
                            check(EntityType::Task, parent)?;
                        }
                    }
                }
                Payload::AddRelation(relation) | Payload::RemoveRelation(relation) => {
                    check(EntityType::Task, relation.peer)?;
                }
                Payload::SetField { .. }
                | Payload::UnsetField { .. }
                | Payload::SetBody(_)
                | Payload::Conflict(_)
                | Payload::Resolve(_) => {}
            }
            // The references are in history order, after the operation's author and placement.
            while let Some((_, id)) = identity_fields.next_if(|(op, _)| *op == operation) {
                check(EntityType::Identity, id)?;
            }
        }
        Ok(self.log)
    }
}

impl Schema {
    pub fn read_log(
        &self,
        entity_type: EntityType,
        entity: EntityId,
        records: impl IntoIterator<Item = Record>,
    ) -> Result<CheckedLog, LogError> {
        self.read(entity_type, entity, || OrderedRecords::new(records))
    }

    pub fn read_ordered_log(
        &self,
        entity_type: EntityType,
        entity: EntityId,
        records: OrderedRecords,
    ) -> Result<CheckedLog, LogError> {
        self.read(entity_type, entity, || Ok(records))
    }

    fn read(
        &self,
        entity_type: EntityType,
        entity: EntityId,
        order: impl FnOnce() -> Result<OrderedRecords, RecordOrderError>,
    ) -> Result<CheckedLog, LogError> {
        if entity == UNASSIGNED {
            return Err(LogError::ReservedEntity);
        }
        let log = Log::at(
            entity_type,
            entity,
            order().map_err(trail_log::Error::from)?,
        )?;
        let mut identity_fields = Vec::new();
        for entry in log.entries() {
            let operation = entry.record().id();
            if entry.record().operation().origin().author() == Some(UNASSIGNED) {
                return Err(LogError::ReservedAuthor { operation });
            }
            let check_field = |field: &FieldName, value: &Value| {
                if let fields::CheckedValue::IdentityReference(id) =
                    self.check_field_value(entity_type, field, value)?
                {
                    identity_fields.push((operation, id));
                }
                Ok(())
            };
            self.check_payload(entity_type, entry.payload(), check_field)
                .map_err(|source| LogError::InvalidOperation { operation, source })?;
        }
        Ok(CheckedLog {
            log,
            identity_fields,
        })
    }

    fn check_payload(
        &self,
        entity_type: EntityType,
        payload: &Payload,
        mut check_field: impl FnMut(&FieldName, &Value) -> Result<(), FieldError>,
    ) -> Result<(), FieldError> {
        match payload {
            Payload::Create(create) => {
                if let Some(placement) = &create.placement
                    && self.stored_task_kind(&placement.kind).is_none()
                {
                    return Err(FieldError::UnknownKind(placement.kind.clone()));
                }
                for (field, value) in &create.fields {
                    check_field(field, value)?;
                }
                if let Some(field) = fields::for_type(entity_type)
                    .iter()
                    .find(|field| field.required && !create.fields.contains_key(&field.name))
                {
                    return Err(FieldError::Missing(field.name.clone()));
                }
                Ok(())
            }
            Payload::SetField { field, value } => check_field(field, value),
            Payload::UnsetField { field } => check_unset(entity_type, field),
            Payload::AddRelation(relation) | Payload::RemoveRelation(relation) => {
                self.check_relation(&relation.relation)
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
            Payload::SetBody(_) => Ok(()),
        }
    }

    fn check_relation(&self, relation: &RelationType) -> Result<(), FieldError> {
        if self.relation_types().contains(relation) {
            Ok(())
        } else {
            Err(FieldError::UnknownRelation(relation.clone()))
        }
    }

    fn check_field_value(
        &self,
        entity_type: EntityType,
        field: &FieldName,
        value: &Value,
    ) -> Result<fields::CheckedValue, FieldError> {
        let entry = known_field(entity_type, field)?;
        entry
            .form
            .check(self, value)
            .ok_or_else(|| FieldError::WrongForm {
                field: field.clone(),
                expected: entry.form,
            })
    }
}

fn check_unset(entity_type: EntityType, field: &FieldName) -> Result<(), FieldError> {
    if known_field(entity_type, field)?.required {
        Err(FieldError::Required(field.clone()))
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
