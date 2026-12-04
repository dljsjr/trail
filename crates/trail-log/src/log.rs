use std::collections::BTreeSet;

use trail_id::{EntityId, OpId};
use trail_op::{EntityType, OpKind, Record};
use trail_payload::{ConflictKind, Payload, decode};

use crate::{Entry, Error};

/// The operations of one entity in log order, `(lamport, id)` (storage spec
/// 7.1), and valid by spec 7.2.
#[derive(Debug, Clone, PartialEq)]
pub struct Log {
    entity: EntityId,
    entity_type: EntityType,
    entries: Vec<Entry>,
}

impl Log {
    /// Orders `records` and checks them (storage spec 7.2). `entity_type` is
    /// the type of the tree directory that holds the log.
    pub fn new(
        entity_type: EntityType,
        records: impl IntoIterator<Item = Record>,
    ) -> Result<Self, Error> {
        let mut records: Vec<Record> = records.into_iter().collect();
        records.sort_by_key(|record| (record.lamport(), record.id()));
        if let Some(pair) = records.windows(2).find(|pair| pair[0].id() == pair[1].id()) {
            return Err(Error::Duplicate(pair[0].id()));
        }
        let first = records.first().ok_or(Error::Empty)?;
        if first.operation().kind != OpKind::Create {
            return Err(Error::FirstNotCreate(first.id()));
        }
        let entity = EntityId::from(first.id());

        let mut entries = Vec::with_capacity(records.len());
        for (position, record) in records.into_iter().enumerate() {
            if position > 0 && record.operation().kind == OpKind::Create {
                return Err(Error::SecondCreate(record.id()));
            }
            if record.entity() != entity {
                return Err(Error::OtherEntity(record.id()));
            }
            if record.entity_type() != entity_type {
                return Err(Error::OtherType(record.id()));
            }
            entries.push(entry(record)?);
        }
        check_references(&entries)?;
        Ok(Log {
            entity,
            entity_type,
            entries,
        })
    }

    pub fn entity(&self) -> EntityId {
        self.entity
    }

    pub fn entity_type(&self) -> EntityType {
        self.entity_type
    }

    /// The entries in log order.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }
}

fn entry(record: Record) -> Result<Entry, Error> {
    let payload = decode(record.operation()).map_err(|source| Error::InvalidPayload {
        operation: record.id(),
        source,
    })?;
    Ok(Entry { record, payload })
}

/// Spec 7.2 rules 7 and 8: what `resolves`, and the parents and base of a
/// concurrent conflict, name must be in the log.
fn check_references(entries: &[Entry]) -> Result<(), Error> {
    let ids: BTreeSet<OpId> = entries.iter().map(|entry| entry.record().id()).collect();
    let conflicts: BTreeSet<OpId> = entries
        .iter()
        .filter(|entry| entry.record().operation().kind == OpKind::Conflict)
        .map(|entry| entry.record().id())
        .collect();
    for entry in entries {
        let operation = entry.record().id();
        if let Some(&resolved) = entry
            .record()
            .resolves()
            .iter()
            .find(|resolved| !conflicts.contains(resolved))
        {
            return Err(Error::ResolvesNoConflict {
                operation,
                resolved,
            });
        }
        if let Payload::Conflict(conflict) = entry.payload()
            && let ConflictKind::Concurrent { base } = &conflict.kind
            && let Some(&named) = conflict
                .parents
                .iter()
                .chain([base])
                .find(|named| !ids.contains(named))
        {
            return Err(Error::NamesUnknownOperation {
                conflict: operation,
                named,
            });
        }
    }
    Ok(())
}
