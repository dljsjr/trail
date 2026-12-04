//! Groups open observations by part for task files and command output.

use std::collections::{BTreeMap, BTreeSet, btree_map};

use trail_id::OpId;
use trail_jcs::Value;
use trail_log::{ConflictValues, ObservedConflict, Values};
use trail_payload::FieldName;

#[derive(Debug, Clone, PartialEq)]
pub enum ConflictView {
    Field {
        name: FieldName,
        values: ConflictSides<Option<Value>>,
    },
    Body(ConflictSides<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConflictSides<T> {
    pub ids: Vec<OpId>,
    pub base: T,
    pub sides: Vec<T>,
}

impl<T> ConflictSides<T> {
    pub fn try_map<U, E>(
        self,
        mut show: impl FnMut(T) -> Result<U, E>,
    ) -> Result<ConflictSides<U>, E> {
        Ok(ConflictSides {
            ids: self.ids,
            base: show(self.base)?,
            sides: self.sides.into_iter().map(show).collect::<Result<_, _>>()?,
        })
    }
}

pub fn conflicts(open: &[ObservedConflict]) -> Vec<ConflictView> {
    let mut fields = BTreeMap::new();
    let mut body: Option<Group<String>> = None;
    for conflict in open {
        match &conflict.values {
            ConflictValues::Field { name, values } => match fields.entry(name) {
                btree_map::Entry::Vacant(slot) => {
                    slot.insert(Group::new(conflict, values));
                }
                btree_map::Entry::Occupied(mut slot) => slot.get_mut().add(conflict, values),
            },
            ConflictValues::Body(values) => match &mut body {
                Some(group) => group.add(conflict, values),
                None => body = Some(Group::new(conflict, values)),
            },
        }
    }
    fields
        .into_iter()
        .map(|(name, group)| ConflictView::Field {
            name: name.clone(),
            values: group.finish(),
        })
        .chain(body.map(|group| ConflictView::Body(group.finish())))
        .collect()
}

struct Group<T> {
    ids: BTreeSet<OpId>,
    base_rank: (u64, OpId),
    values: Values<T>,
}

impl<T: Clone> Group<T> {
    fn new(conflict: &ObservedConflict, values: &Values<T>) -> Self {
        Self {
            ids: BTreeSet::from([conflict.id]),
            base_rank: conflict.base_rank,
            values: values.clone(),
        }
    }

    fn add(&mut self, conflict: &ObservedConflict, values: &Values<T>) {
        self.ids.insert(conflict.id);
        if conflict.base_rank > self.base_rank {
            self.base_rank = conflict.base_rank;
            self.values.base = values.base.clone();
        }
        self.values.sides.extend(
            values
                .sides
                .iter()
                .map(|(key, value)| (key.clone(), value.clone())),
        );
    }

    fn finish(self) -> ConflictSides<T> {
        ConflictSides {
            ids: self.ids.into_iter().collect(),
            base: self.values.base,
            sides: self.values.sides.into_values().collect(),
        }
    }
}
