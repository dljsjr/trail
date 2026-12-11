use std::collections::BTreeMap;

use trail_conflict_view::ConflictView as Stored;
use trail_entity::{CheckedField, TaskConflict};
use trail_id::EntityId;
use trail_payload::{ConflictPart, FieldName};

use crate::{Error, FieldValue, Label};

pub use trail_conflict_view::ConflictSides;

#[derive(Debug, Clone, PartialEq)]
pub enum ParentLabel {
    Project(Label),
    Parent(Label),
}

impl ParentLabel {
    pub fn line(&self) -> (&'static str, &Label) {
        match self {
            Self::Project(label) => ("project", label),
            Self::Parent(label) => ("parent", label),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConflictView {
    Field {
        name: FieldName,
        values: ConflictSides<Option<FieldValue>>,
    },
    Body(ConflictSides<String>),
    Parent(ConflictSides<ParentLabel>),
}

impl ConflictView {
    pub fn part(&self) -> ConflictPart {
        match self {
            Self::Field { name, .. } => ConflictPart::Field(name.clone()),
            Self::Body(_) => ConflictPart::Body,
            Self::Parent(_) => ConflictPart::Parent,
        }
    }
}

pub(crate) fn labeled(
    open: &[TaskConflict],
    identities: &BTreeMap<EntityId, String>,
    mut label_parent: impl FnMut(EntityId) -> Result<ParentLabel, Error>,
) -> Result<Vec<ConflictView>, Error> {
    trail_conflict_view::conflicts(open)
        .into_iter()
        .map(|conflict| {
            Ok(match conflict {
                Stored::Body(values) => ConflictView::Body(values),
                Stored::Parent(values) => ConflictView::Parent(ConflictSides {
                    ids: values.ids,
                    base: label_parent(values.base)?,
                    sides: values.sides.try_map(&mut label_parent)?,
                }),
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
        })
        .collect()
}
