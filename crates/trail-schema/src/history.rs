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
            if let Payload::SetField { field, .. } = entry.payload() {
                self.check_field(entity_type, field).map_err(|source| {
                    LogError::InvalidOperation {
                        operation: entry.record().id(),
                        source,
                    }
                })?;
            }
        }
        Ok(log)
    }

    fn check_field(&self, entity_type: EntityType, field: &FieldName) -> Result<(), FieldError> {
        if fields::for_type(entity_type).contains(field) {
            Ok(())
        } else {
            Err(FieldError::Unknown(field.clone()))
        }
    }
}
