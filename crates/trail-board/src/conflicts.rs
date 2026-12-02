use std::collections::BTreeMap;

use trail_conflict_view::ConflictView as Stored;
use trail_id::{EntityId, OpId};
use trail_payload::{FieldName, Part, PartValue};

use crate::{
    FieldValue, Label,
    state::{State, identity_reference, task_label},
};

pub use trail_conflict_view::{Note as ConflictNote, NoteKind as ConflictNoteKind};

#[derive(Debug, Clone, PartialEq)]
pub enum ConflictView {
    Field {
        name: FieldName,
        values: ConflictSides<FieldValue>,
    },
    Placement(ConflictSides<PlacementView>),
    Body(ConflictSides<String>),
    Note(ConflictNote),
}

impl ConflictView {
    pub fn part(&self) -> Option<Part> {
        match self {
            Self::Field { name, .. } => Some(Part::Field(name.clone())),
            Self::Body(_) => Some(Part::Body),
            Self::Placement(_) => Some(Part::Placement),
            Self::Note(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConflictSides<T> {
    pub ids: Vec<OpId>,
    pub base: T,
    pub sides: Vec<T>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacementView {
    pub project: Label,
    pub kind: String,
    pub parent: Option<Label>,
}

impl State {
    pub(crate) fn conflicts_by_target(&self) -> BTreeMap<EntityId, Vec<Stored>> {
        let mut conflicts = BTreeMap::<_, Vec<_>>::new();
        for entity in self
            .tasks
            .values()
            .chain(self.projects.values())
            .chain(self.identities.values())
        {
            let open = &entity.projection.open_conflicts;
            for (target, views) in trail_conflict_view::conflicts(&entity.log, open) {
                conflicts.entry(target).or_default().extend(views);
            }
        }
        conflicts
    }
}

pub(crate) struct ConflictLabels<'a> {
    pub state: &'a State,
    pub keys: &'a BTreeMap<EntityId, String>,
    pub identities: &'a BTreeMap<EntityId, String>,
    pub vocabulary: &'a trail_vocab::Vocabulary,
}

impl ConflictLabels<'_> {
    pub(crate) fn view(&self, conflict: Stored, task: bool) -> ConflictView {
        let (part, ids, base, sides) = match conflict {
            Stored::Note(note) => return ConflictView::Note(note),
            Stored::Concurrent {
                part,
                ids,
                base,
                sides,
            } => (part, ids, base, sides),
        };
        match part {
            Part::Field(name) => {
                let identity_field = task
                    && self
                        .vocabulary
                        .task_identity_fields()
                        .contains(&name.as_str());
                let values = map_sides(ids, base, sides, |value| {
                    let PartValue::Field(value) = value else {
                        unreachable!("a field has a field value")
                    };
                    if identity_field
                        && let Some(label) = identity_reference(&value, self.identities)
                    {
                        return FieldValue::Identity(label);
                    }
                    FieldValue::Value(value)
                });
                ConflictView::Field { name, values }
            }
            Part::Placement => ConflictView::Placement(map_sides(ids, base, sides, |value| {
                let PartValue::Placement(value) = value else {
                    unreachable!("a placement has a placement value")
                };
                PlacementView {
                    project: self.state.project_label(value.project),
                    kind: value.kind,
                    parent: value.parent.map(|id| task_label(id, self.keys)),
                }
            })),
            Part::Body => ConflictView::Body(map_sides(ids, base, sides, |value| {
                let PartValue::Body(body) = value else {
                    unreachable!("a body has a body value")
                };
                body
            })),
            Part::Relation(_) => unreachable!("a relation conflict is a note"),
        }
    }
}

fn map_sides<T>(
    ids: Vec<OpId>,
    base: PartValue,
    sides: Vec<PartValue>,
    mut label: impl FnMut(PartValue) -> T,
) -> ConflictSides<T> {
    ConflictSides {
        ids,
        base: label(base),
        sides: sides.into_iter().map(label).collect(),
    }
}
