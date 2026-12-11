//! Groups open observations by part for task files and command output.

use std::collections::{BTreeMap, BTreeSet, btree_map};

use trail_id::{EntityId, OpId};
use trail_log::{ConflictValues, OpenConflict, Sides, Values};
use trail_payload::FieldName;

#[derive(Debug, Clone, PartialEq)]
pub enum ConflictView<V> {
    Field {
        name: FieldName,
        values: ConflictSides<Option<V>>,
    },
    Body(ConflictSides<String>),
    Parent(ConflictSides<EntityId>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConflictSides<T> {
    pub ids: Vec<OpId>,
    pub base: T,
    pub sides: Sides<T>,
}

impl<T> ConflictSides<T> {
    pub fn try_map<U, E>(
        self,
        mut show: impl FnMut(T) -> Result<U, E>,
    ) -> Result<ConflictSides<U>, E> {
        Ok(ConflictSides {
            ids: self.ids,
            base: show(self.base)?,
            sides: self.sides.try_map(show)?,
        })
    }
}

pub fn conflicts<V: Clone>(open: &[OpenConflict<V>]) -> Vec<ConflictView<V>> {
    let mut fields = BTreeMap::new();
    let mut body = None;
    let mut parent = None;
    for conflict in open {
        match &conflict.values {
            ConflictValues::Field { name, values } => match fields.entry(name) {
                btree_map::Entry::Vacant(slot) => {
                    slot.insert(Group::new(conflict, values));
                }
                btree_map::Entry::Occupied(mut slot) => slot.get_mut().add(conflict, values),
            },
            ConflictValues::Body(values) => add(&mut body, conflict, values),
            ConflictValues::Parent(values) => add(&mut parent, conflict, values),
        }
    }
    fields
        .into_iter()
        .map(|(name, group)| ConflictView::Field {
            name: name.clone(),
            values: group.finish(),
        })
        .chain(body.map(|group| ConflictView::Body(group.finish())))
        .chain(parent.map(|group| ConflictView::Parent(group.finish())))
        .collect()
}

fn add<T: Clone, V>(slot: &mut Option<Group<T>>, conflict: &OpenConflict<V>, values: &Values<T>) {
    match slot {
        Some(group) => group.add(conflict, values),
        None => *slot = Some(Group::new(conflict, values)),
    }
}

struct Group<T> {
    ids: BTreeSet<OpId>,
    base_rank: (u64, OpId),
    values: Values<T>,
}

impl<T: Clone> Group<T> {
    fn new<V>(conflict: &OpenConflict<V>, values: &Values<T>) -> Self {
        Self {
            ids: BTreeSet::from([conflict.id]),
            base_rank: conflict.base_rank,
            values: values.clone(),
        }
    }

    fn add<V>(&mut self, conflict: &OpenConflict<V>, values: &Values<T>) {
        self.ids.insert(conflict.id);
        if conflict.base_rank > self.base_rank {
            self.base_rank = conflict.base_rank;
            self.values.base = values.base.clone();
        }
        self.values.sides.extend(&values.sides);
    }

    fn finish(self) -> ConflictSides<T> {
        ConflictSides {
            ids: self.ids.into_iter().collect(),
            base: self.values.base,
            sides: self.values.sides.into_values(),
        }
    }
}
