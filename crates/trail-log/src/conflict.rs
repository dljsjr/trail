use std::{borrow::Cow, collections::BTreeMap};

use trail_id::{EntityId, OpId};
use trail_jcs::{Value, canonical_text};
use trail_payload::{Conflict, ConflictPart, FieldName, Payload};

use crate::{CanonicalSides, Entry, Error};

// Positions are private and used only with the log where they were checked.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Evidence {
    pub(crate) display: OpenConflict,
    pub(crate) observation: usize,
    pub(crate) base: usize,
    pub(crate) parents: Vec<usize>,
}

/// The facts needed to show and group a conflict, without the merge witnesses.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenConflict<V = Value> {
    pub id: OpId,
    pub base_rank: (u64, OpId),
    pub values: ConflictValues<V>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConflictValues<V = Value> {
    Field {
        name: FieldName,
        values: Values<Option<V>>,
    },
    Body(Values<String>),
    Parent(Values<EntityId>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Values<T> {
    pub base: T,
    pub sides: CanonicalSides<T>,
}

impl Evidence {
    pub(crate) fn read(
        conflict: &Conflict,
        observation: usize,
        entries: &[Entry],
        by_id: &BTreeMap<OpId, usize>,
    ) -> Result<Self, Error> {
        let id = entries[observation].record().id();
        let named = |named| {
            by_id
                .get(&named)
                .copied()
                .ok_or(Error::NamesUnknownOperation {
                    conflict: id,
                    named,
                })
        };
        let base = named(conflict.base)?;
        let parents = conflict
            .parents
            .iter()
            .map(|&id| named(id))
            .collect::<Result<Vec<_>, _>>()?;
        let setters = || parents.iter().map(|&index| &entries[index]);
        let values = match &conflict.part {
            ConflictPart::Field(name) => ConflictValues::Field {
                name: name.clone(),
                values: values(
                    id,
                    &entries[base],
                    setters(),
                    |payload| {
                        payload
                            .field_value(name)
                            .map(|value| value.map(Cow::into_owned))
                    },
                    |value| value.clone(),
                )?,
            },
            ConflictPart::Body => ConflictValues::Body(values(
                id,
                &entries[base],
                setters(),
                |payload| payload.body_value().map(str::to_owned),
                |body| Some(Value::String(body.clone())),
            )?),
            ConflictPart::Parent => ConflictValues::Parent(values(
                id,
                &entries[base],
                setters(),
                Payload::parent_value,
                |parent| Some(Value::String(parent.to_string())),
            )?),
        };
        Ok(Self {
            display: OpenConflict {
                id,
                base_rank: entries[base].record().log_order(),
                values,
            },
            observation,
            base,
            parents,
        })
    }
}

impl<V> OpenConflict<V> {
    pub fn targets(&self, part: &trail_payload::Part) -> bool {
        use trail_payload::Part;
        match (&self.values, part) {
            (ConflictValues::Field { name, .. }, Part::Field(field)) => name == field,
            (ConflictValues::Body(_), Part::Body) | (ConflictValues::Parent(_), Part::Parent) => {
                true
            }
            _ => false,
        }
    }
}

fn values<'a, T>(
    conflict: OpId,
    base: &Entry,
    parents: impl Iterator<Item = &'a Entry>,
    value_of: impl Fn(&Payload) -> Option<T>,
    json: impl Fn(&T) -> Option<Value>,
) -> Result<Values<T>, Error> {
    let value = |entry: &Entry| {
        value_of(entry.payload()).ok_or_else(|| Error::DoesNotSetConflictPart {
            conflict,
            named: entry.record().id(),
        })
    };
    let bytes = |value: &T| {
        json(value)
            .as_ref()
            .map(canonical_text)
            .transpose()
            .map_err(|source| Error::ConflictValue { conflict, source })
    };
    let base = value(base)?;
    let base_bytes = bytes(&base)?;
    let mut sides = BTreeMap::new();
    for parent in parents {
        let value = value(parent)?;
        let bytes = bytes(&value)?;
        if bytes != base_bytes {
            sides.insert(bytes, value);
        }
    }
    let sides = CanonicalSides::from_map(sides).ok_or(Error::TooFewConflictSides(conflict))?;
    Ok(Values { base, sides })
}
