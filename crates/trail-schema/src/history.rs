use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_log::Log;
use trail_op::{EntityType, Record};
use trail_payload::{FieldName, Payload};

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
        expected: &'static str,
    },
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
            _ => Ok(()),
        }
    }

    fn check_field_value(
        &self,
        entity_type: EntityType,
        field: &FieldName,
        value: &Value,
    ) -> Result<(), FieldError> {
        let entry = fields::find(entity_type, field.as_str())
            .ok_or_else(|| FieldError::Unknown(field.clone()))?;
        entry
            .form
            .check(value)
            .map_err(|expected| FieldError::WrongForm {
                field: field.clone(),
                expected,
            })
    }
}
