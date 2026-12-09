use std::collections::BTreeMap;

use trail_conflict_view::ConflictView as Stored;
use trail_entity::{CheckedField, TaskConflict};
use trail_id::EntityId;
use trail_payload::{ConflictPart, FieldName};

use crate::{FieldValue, Label};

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
    open: &[TaskConflict],
    identities: &BTreeMap<EntityId, String>,
) -> Vec<ConflictView> {
    trail_conflict_view::conflicts(open)
        .into_iter()
        .map(|conflict| match conflict {
            Stored::Body(values) => ConflictView::Body(values),
            Stored::Field { name, values } => ConflictView::Field {
                name,
                values: values.map(|value| {
                    value.map(|value| match value {
                        CheckedField::Value(value) => FieldValue::Value(value),
                        CheckedField::Identity(id) => {
                            FieldValue::Identity(Label::of(id, identities))
                        }
                    })
                }),
            },
        })
        .collect()
}
