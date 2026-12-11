use std::{borrow::Cow, collections::BTreeMap};

use trail_conflict_view::ConflictView as Stored;
use trail_entity::{CheckedField, TaskConflict};
use trail_id::EntityId;
use trail_jcs::Value;
use trail_payload::{ConflictPart, FieldName, Part};

use crate::{Error, FieldValue, Label, PinnedBoard};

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
    board: &PinnedBoard<'_>,
    open: &[TaskConflict],
    identities: &BTreeMap<EntityId, String>,
) -> Result<Vec<ConflictView>, Error> {
    trail_conflict_view::conflicts(open)
        .into_iter()
        .map(|conflict| {
            Ok(match conflict {
                Stored::Body(values) => {
                    ConflictView::Body(values.try_map(|body| show_text(board, &Part::Body, body))?)
                }
                Stored::Parent(values) => {
                    ConflictView::Parent(values.try_map(|id| board.parent_label(id))?)
                }
                Stored::Field { name, values } => {
                    let part = Part::Field(name.clone());
                    let values = values.try_map(|value| {
                        value
                            .map(|value| show_field(board, &part, value, identities))
                            .transpose()
                    })?;
                    ConflictView::Field { name, values }
                }
            })
        })
        .collect()
}

fn show_field(
    board: &PinnedBoard<'_>,
    part: &Part,
    value: CheckedField,
    identities: &BTreeMap<EntityId, String>,
) -> Result<FieldValue, Error> {
    Ok(match value {
        CheckedField::Value(Value::String(text)) => {
            FieldValue::Value(Value::String(show_text(board, part, text)?))
        }
        CheckedField::Value(value) => FieldValue::Value(value),
        CheckedField::Identity(id) => FieldValue::Identity(Label::of(id, identities)),
    })
}

fn show_text(board: &PinnedBoard<'_>, part: &Part, mut text: String) -> Result<String, Error> {
    if let Cow::Owned(shown) = board.show_citations(part, &text)? {
        text = shown;
    }
    Ok(text)
}
