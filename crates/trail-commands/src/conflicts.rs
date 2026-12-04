use std::collections::BTreeMap;

use trail_conflict_view::ConflictView as Stored;
use trail_id::EntityId;
use trail_jcs::Value;
use trail_log::ObservedConflict;
use trail_op::EntityType;
use trail_payload::{ConflictPart, FieldName};
use trail_schema::fields;

use crate::{Error, FieldValue, state::label};

pub use trail_conflict_view::ConflictSides;

#[derive(Debug, Clone, PartialEq)]
pub enum ConflictView {
    Field {
        name: FieldName,
        values: ConflictSides<Option<FieldValue>>,
    },
    Body(ConflictSides<String>),
}

impl ConflictView {
    pub fn part(&self) -> ConflictPart {
        match self {
            Self::Field { name, .. } => ConflictPart::Field(name.clone()),
            Self::Body(_) => ConflictPart::Body,
        }
    }
}

pub(crate) fn labeled(
    entity: EntityId,
    open: &[ObservedConflict],
    entity_type: EntityType,
    identities: &BTreeMap<EntityId, String>,
) -> Result<Vec<ConflictView>, Error> {
    trail_conflict_view::conflicts(open)
        .into_iter()
        .map(|conflict| match conflict {
            Stored::Body(values) => Ok(ConflictView::Body(values)),
            Stored::Field { name, values } => {
                let values = values.try_map(|value| {
                    value
                        .map(|value| field_value(entity, entity_type, &name, value, identities))
                        .transpose()
                })?;
                Ok(ConflictView::Field { name, values })
            }
        })
        .collect()
}

/// A stored value of the field `name` as it is shown, with an identity labeled
/// (storage spec 5.1).
pub(crate) fn field_value(
    entity: EntityId,
    entity_type: EntityType,
    name: &FieldName,
    value: Value,
    identities: &BTreeMap<EntityId, String>,
) -> Result<FieldValue, Error> {
    if !fields::is_identity_reference(entity_type, name) {
        return Ok(FieldValue::Value(value));
    }
    let id = trail_entity::identity_reference(entity, name, &value)?;
    Ok(FieldValue::Identity(label(id, identities)))
}
