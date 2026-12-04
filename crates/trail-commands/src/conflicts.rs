use std::collections::BTreeMap;

use trail_conflict_view::ConflictView as Stored;
use trail_id::EntityId;
use trail_log::ObservedConflict;
use trail_payload::{ConflictPart, FieldName};

use crate::{FieldValue, state::identity_reference};

pub use trail_conflict_view::ConflictSides;

#[derive(Debug, Clone, PartialEq)]
pub enum ConflictView {
    Field {
        name: FieldName,
        values: ConflictSides<FieldValue>,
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
    open: &[ObservedConflict],
    identity_fields: &[&str],
    identities: &BTreeMap<EntityId, String>,
) -> Vec<ConflictView> {
    trail_conflict_view::conflicts(open)
        .into_iter()
        .map(|conflict| match conflict {
            Stored::Body(values) => ConflictView::Body(values),
            Stored::Field { name, values } => {
                let known_identity_field = identity_fields.contains(&name.as_str());
                let values = values.map(|value| {
                    if known_identity_field
                        && let Some(label) = identity_reference(&value, identities)
                    {
                        return FieldValue::Identity(label);
                    }
                    FieldValue::Value(value)
                });
                ConflictView::Field { name, values }
            }
        })
        .collect()
}
