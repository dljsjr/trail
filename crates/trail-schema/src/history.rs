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

#[derive(Debug, thiserror::Error)]
pub enum FieldError {
    #[error("Unknown field `{0}`")]
    Unknown(FieldName),
    #[error("The initial value of field `{0}` is missing")]
    Missing(FieldName),
    #[error("Field `{field}` must be {expected}")]
    WrongForm {
        field: FieldName,
        expected: fields::Form,
    },
    #[error("Unknown task kind `{0}`")]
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
            self.check_payload(entity_type, entity, entry.payload())
                .map_err(|source| LogError::InvalidOperation {
                    operation: entry.record().id(),
                    source,
                })?;
        }
        Ok(log)
    }

    fn check_payload(
        &self,
        entity_type: EntityType,
        entity: EntityId,
        payload: &Payload,
    ) -> Result<(), FieldError> {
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
                    Assignment::Relation { relation, .. } => {
                        self.check_relation(&relation.relation)
                    }
                    Assignment::Body(_) => Ok(()),
                },
                Resolution::Closes(targets) => {
                    targets.iter().try_for_each(|target| match &target.part {
                        Part::Field(field) if target.entity == entity => {
                            known_field(entity_type, field).map(|_| ())
                        }
                        // A close can name an entity of unknown type, including one not in this repository.
                        Part::Field(field)
                            if EntityType::ALL
                                .into_iter()
                                .any(|ty| fields::is_known(ty, field.as_str())) =>
                        {
                            Ok(())
                        }
                        Part::Field(field) => Err(FieldError::Unknown(field.clone())),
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

fn known_field(
    entity_type: EntityType,
    field: &FieldName,
) -> Result<&'static fields::Field, FieldError> {
    fields::find(entity_type, field.as_str()).ok_or_else(|| FieldError::Unknown(field.clone()))
}
