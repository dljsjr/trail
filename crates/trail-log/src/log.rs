use std::collections::{BTreeMap, BTreeSet};

use trail_id::EntityId;
use trail_op::{EntityType, OpKind, OrderedRecords, Record, Timestamp};
use trail_payload::{Payload, decode};

use crate::{Entry, Error, OpenConflict, conflict::Evidence};

/// The operations of one entity in log order, `(lamport, id)`, which doesn't
/// depend on the order in which they arrived. The history is valid: it has one
/// `create`, first, and every operation belongs to the entity.
#[derive(Debug, Clone, PartialEq)]
pub struct Log {
    entity: EntityId,
    entity_type: EntityType,
    entries: Vec<Entry>,
    conflicts: Vec<Evidence>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

impl Log {
    /// Orders `records` and checks them. `entity_type` is the type of the tree
    /// directory that holds the log.
    pub fn new(
        entity_type: EntityType,
        records: impl IntoIterator<Item = Record>,
    ) -> Result<Self, Error> {
        Self::build(entity_type, None, OrderedRecords::new(records)?)
    }

    /// Reads a complete history from the directory for `entity`.
    pub fn at(
        entity_type: EntityType,
        entity: EntityId,
        records: OrderedRecords,
    ) -> Result<Self, Error> {
        Self::build(entity_type, Some(entity), records)
    }

    fn build(
        entity_type: EntityType,
        location: Option<EntityId>,
        records: OrderedRecords,
    ) -> Result<Self, Error> {
        let (first, changes) = records.into_parts();
        if *first.operation().kind() != OpKind::Create {
            return Err(Error::FirstNotCreate(first.id()));
        }
        let entity = location.unwrap_or_else(|| EntityId::from(first.id()));
        let checked_entry = |record| {
            check_record_location(entity_type, entity, &record)?;
            entry(record)
        };

        let created_at = first.operation().ts;
        let mut updated_at = created_at;
        let mut entries = Vec::with_capacity(1 + changes.len());
        entries.push(checked_entry(first)?);
        for record in changes {
            if *record.operation().kind() == OpKind::Create {
                return Err(Error::SecondCreate(record.id()));
            }
            updated_at = updated_at.max(record.operation().ts);
            entries.push(checked_entry(record)?);
        }
        let conflicts = check_references(&entries)?;
        Ok(Log {
            entity,
            entity_type,
            entries,
            conflicts,
            created_at,
            updated_at,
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

    pub fn created_at(&self) -> Timestamp {
        self.created_at
    }

    pub fn updated_at(&self) -> Timestamp {
        self.updated_at
    }

    pub fn open_conflicts(&self) -> impl ExactSizeIterator<Item = ObservedConflict<'_>> {
        self.conflicts.iter().map(|evidence| ObservedConflict {
            display: &evidence.display,
            log: self,
            evidence,
        })
    }
}

/// An open observation and the entries it names in its checked log.
pub struct ObservedConflict<'a> {
    pub display: &'a OpenConflict,
    log: &'a Log,
    evidence: &'a Evidence,
}

impl<'a> ObservedConflict<'a> {
    pub fn entry(&self) -> &'a Entry {
        &self.log.entries[self.evidence.observation]
    }

    pub fn base(&self) -> &'a Entry {
        &self.log.entries[self.evidence.base]
    }

    pub fn parents(&self) -> impl ExactSizeIterator<Item = &'a Entry> {
        self.evidence
            .parents
            .iter()
            .map(|&index| &self.log.entries[index])
    }
}

/// Also used by the operation index, which reads only the changes since a parent.
pub fn check_record_location(
    entity_type: EntityType,
    entity: EntityId,
    record: &Record,
) -> Result<(), Error> {
    if record.entity() != entity {
        return Err(Error::OtherEntity(record.id()));
    }
    if record.entity_type() != entity_type {
        return Err(Error::OtherType(record.id()));
    }
    Ok(())
}

fn entry(record: Record) -> Result<Entry, Error> {
    let payload = decode(record.operation()).map_err(|source| Error::InvalidPayload {
        operation: record.id(),
        source,
    })?;
    Ok(Entry { record, payload })
}

fn check_references(entries: &[Entry]) -> Result<Vec<Evidence>, Error> {
    let mut by_id = None;
    let mut resolved_ids = BTreeSet::new();
    let mut conflicts = Vec::new();
    for (position, entry) in entries.iter().enumerate() {
        let observes = match entry.payload() {
            Payload::Conflict(conflict) => Some(conflict),
            _ => None,
        };
        if entry.record().resolves().is_empty() && observes.is_none() {
            continue;
        }
        let by_id = by_id.get_or_insert_with(|| {
            entries
                .iter()
                .enumerate()
                .map(|(index, entry)| (entry.record().id(), index))
                .collect::<BTreeMap<_, _>>()
        });
        let operation = entry.record().id();
        for &resolved in entry.record().resolves() {
            if !by_id
                .get(&resolved)
                .is_some_and(|&index| matches!(entries[index].payload(), Payload::Conflict(_)))
            {
                return Err(Error::ResolvesNoConflict {
                    operation,
                    resolved,
                });
            }
            resolved_ids.insert(resolved);
        }
        if let Some(conflict) = observes {
            conflicts.push(Evidence::read(conflict, position, entries, by_id)?);
        }
    }
    conflicts.retain(|conflict| !resolved_ids.contains(&conflict.display.id));
    Ok(conflicts)
}
