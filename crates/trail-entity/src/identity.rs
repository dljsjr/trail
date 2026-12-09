use trail_id::EntityId;
use trail_one_line::OneLine;
use trail_op::{EntityType, OrderedRecords};
use trail_schema::{CheckedLog, LogError, Schema, TypedLog, fields::IdentityFields};

use crate::Entity;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub name: OneLine,
    pub email: Option<OneLine>,
    pub aliases: Vec<String>,
}

impl Entity for Identity {
    type Fields = IdentityFields;
    const KIND: EntityType = EntityType::Identity;

    fn read_log(
        schema: &Schema,
        entity: EntityId,
        records: OrderedRecords,
    ) -> Result<CheckedLog<IdentityFields>, LogError> {
        schema.read_identity_log(entity, records)
    }

    fn project(log: TypedLog<'_, IdentityFields>) -> Self {
        let fields = log.fields();
        Self {
            name: fields.name.clone(),
            email: fields.email.clone(),
            aliases: fields.aliases.clone().unwrap_or_default(),
        }
    }
}
