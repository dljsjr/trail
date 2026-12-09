use std::collections::BTreeMap;

use trail_id::OpId;
use trail_jcs::{Value, canonical_text};
use trail_payload::{Conflict, ConflictPart, FieldName, Payload};

use crate::{Entry, Error};

/// An open observation and the entries it names in its checked log.
pub struct ObservedConflict<'a> {
    pub display: &'a OpenConflict,
    entries: &'a [Entry],
    evidence: &'a Evidence,
}

impl<'a> ObservedConflict<'a> {
    pub fn entry(&self) -> &'a Entry {
        &self.entries[self.evidence.observation]
    }

    pub fn base(&self) -> &'a Entry {
        &self.entries[self.evidence.base]
    }

    pub fn parents(&self) -> impl ExactSizeIterator<Item = &'a Entry> {
        self.evidence
            .parents
            .iter()
            .map(|&index| &self.entries[index])
    }
}

// Positions are private and used only with the log where they were checked.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Evidence {
    pub(crate) display: OpenConflict,
    observation: usize,
    base: usize,
    parents: Vec<usize>,
}

/// The facts needed to show and group a conflict, without the merge witnesses.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenConflict {
    pub id: OpId,
    pub base_rank: (u64, OpId),
    pub values: ConflictValues,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConflictValues {
    Field {
        name: FieldName,
        values: Values<Option<Value>>,
    },
    Body(Values<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Values<T> {
    pub base: T,
    pub sides: BTreeMap<Option<String>, T>,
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
                    |payload| payload.field_value(name).map(|value| value.cloned()),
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

    pub(crate) fn in_log<'a>(&'a self, entries: &'a [Entry]) -> ObservedConflict<'a> {
        ObservedConflict {
            display: &self.display,
            entries,
            evidence: self,
        }
    }
}

impl OpenConflict {
    pub fn targets(&self, part: &trail_payload::Part) -> bool {
        use trail_payload::Part;
        match (&self.values, part) {
            (ConflictValues::Field { name, .. }, Part::Field(field)) => name == field,
            (ConflictValues::Body(_), Part::Body) => true,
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
    if sides.len() < 2 {
        return Err(Error::TooFewConflictSides(conflict));
    }
    Ok(Values { base, sides })
}
