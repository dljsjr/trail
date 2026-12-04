use trail_id::{EntityId, OpId};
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
                for field in create.fields.keys() {
                    self.check_field(entity_type, field)?;
                }
                if let Some(field) = fields::for_type(entity_type)
                    .iter()
                    .find(|field| field.required && !create.fields.contains_key(&field.name))
                {
                    return Err(FieldError::Missing(field.name.clone()));
                }
                Ok(())
            }
            Payload::SetField { field, .. } => self.check_field(entity_type, field),
            _ => Ok(()),
        }
    }

    fn check_field(&self, entity_type: EntityType, field: &FieldName) -> Result<(), FieldError> {
        if fields::for_type(entity_type)
            .iter()
            .any(|entry| &entry.name == field)
        {
            Ok(())
        } else {
            Err(FieldError::Unknown(field.clone()))
        }
    }
}
