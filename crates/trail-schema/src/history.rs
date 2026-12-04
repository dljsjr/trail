use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_log::Log;
use trail_op::{EntityType, Record};
use trail_payload::{Assignment, ConflictPart, FieldName, Part, Payload, RelationType, Resolution};

use crate::{Schema, fields};

#[derive(Debug, thiserror::Error)]
pub enum LogError {
    #[error(transparent)]
    Structure(#[from] trail_log::Error),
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

impl Schema {
    pub fn read_log(
        &self,
        entity_type: EntityType,
        entity: EntityId,
        records: impl IntoIterator<Item = Record>,
    ) -> Result<Log, LogError> {
        let log = Log::at(entity_type, entity, records)?;
        for entry in log.entries() {
            self.check_payload(entity_type, entry.payload())
                .map_err(|source| LogError::InvalidOperation {
                    operation: entry.record().id(),
                    source,
                })?;
        }
        Ok(log)
    }

    fn check_payload(&self, entity_type: EntityType, payload: &Payload) -> Result<(), FieldError> {
        match payload {
            Payload::Create(create) => {
                if let Some(placement) = &create.placement
                    && self.stored_task_kind(&placement.kind).is_none()
                {
                    return Err(FieldError::UnknownKind(placement.kind.clone()));
                }
                for (field, value) in &create.fields {
                    self.check_field_value(entity_type, field, value)?;
                }
                if let Some(field) = fields::for_type(entity_type)
                    .iter()
                    .find(|field| field.required && !create.fields.contains_key(&field.name))
                {
                    return Err(FieldError::Missing(field.name.clone()));
                }
                Ok(())
            }
            Payload::SetField { field, value } => self.check_field_value(entity_type, field, value),
            Payload::UnsetField { field } => check_unset(entity_type, field),
            Payload::AddRelation(relation) | Payload::RemoveRelation(relation) => {
                self.check_relation(&relation.relation)
            }
            Payload::Conflict(conflict) => match &conflict.part {
                ConflictPart::Body => Ok(()),
                ConflictPart::Field(field) => known_field(entity_type, field).map(|_| ()),
            },
            Payload::Resolve(resolve) => match &resolve.resolution {
                Resolution::Sets { assignment, .. } => match assignment {
                    Assignment::Field { field, value } => {
                        self.check_field_value(entity_type, field, value)
                    }
                    Assignment::UnsetField(field) => check_unset(entity_type, field),
                    Assignment::Relation { relation, .. } => {
                        self.check_relation(&relation.relation)
                    }
                    Assignment::Body(_) => Ok(()),
                },
                Resolution::Closes(targets) => {
                    targets.iter().try_for_each(|target| match &target.part {
                        Part::Field(field) => known_field(entity_type, field).map(|_| ()),
                        Part::Relation(relation) => self.check_relation(&relation.relation),
                        Part::Body => Ok(()),
                    })
                }
            },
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
    ) -> Result<(), FieldError> {
        let entry = known_field(entity_type, field)?;
        if entry.form.accepts(self, value) {
            Ok(())
        } else {
            Err(FieldError::WrongForm {
                field: field.clone(),
                expected: entry.form,
            })
        }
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
