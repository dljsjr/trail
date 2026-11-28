use std::collections::BTreeSet;

use trail_id::{EntityId, OpId};
use trail_op::{Form, Record};
use trail_payload::{ConflictKind, Decoded, Payload, Resolution, decode};

use crate::{Entry, Error};

/// The operations of one entity in log order, `(lamport, id)` (storage spec
/// 7.1), and valid by spec 7.2.
#[derive(Debug, Clone, PartialEq)]
pub struct Log {
    entity: EntityId,
    entity_type: String,
    entries: Vec<Entry>,
}

impl Log {
    /// Orders `records` and checks them (storage spec 7.2). `entity_type` is
    /// the type of the tree directory that holds the log.
    pub fn new(
        entity_type: &str,
        records: impl IntoIterator<Item = Record>,
    ) -> Result<Self, Error> {
        let mut records: Vec<Record> = records.into_iter().collect();
        records.sort_by_key(|record| (record.lamport(), record.id()));
        if let Some(pair) = records.windows(2).find(|pair| pair[0].id() == pair[1].id()) {
            return Err(Error::Duplicate(pair[0].id()));
        }
        let first = records.first().ok_or(Error::Empty)?;
        if op_name(first) != "create" {
            return Err(Error::FirstNotCreate(first.id()));
        }
        let entity = EntityId::from(first.id());

        let mut entries = Vec::with_capacity(records.len());
        for (position, record) in records.into_iter().enumerate() {
            if position > 0 && op_name(&record) == "create" {
                return Err(Error::SecondCreate(record.id()));
            }
            if record.entity() != entity {
                return Err(Error::OtherEntity(record.id()));
            }
            if record.entity_type() != entity_type {
                return Err(Error::OtherType(record.id()));
            }
            entries.push(entry(record, entity)?);
        }
        check_references(&entries)?;
        Ok(Log {
            entity,
            entity_type: entity_type.to_owned(),
            entries,
        })
    }

    pub fn entity(&self) -> EntityId {
        self.entity
    }

    pub fn entity_type(&self) -> &str {
        &self.entity_type
    }

    /// The entries in log order.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Whether the log holds an operation that this reader keeps but does not
    /// apply (storage spec 15.2 rule 2).
    pub fn holds_operations_not_understood(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.understood().is_none())
    }

    /// The Lamport time of the next operation appended to this log: one more
    /// than the highest in it (storage spec 7.3 rule 1).
    pub fn next_lamport(&self) -> u64 {
        let last = self.entries.last().expect("a valid log is not empty");
        last.record().lamport() + 1
    }
}

fn op_name(record: &Record) -> &str {
    match record.form() {
        Form::Understood(operation) => operation.kind.as_str(),
        Form::NotUnderstood(foreign) => &foreign.op,
    }
}

/// Decodes the payload of an understood operation and checks what the payload
/// says about the operation's own entity (storage spec 4.9, 4.10).
fn entry(record: Record, entity: EntityId) -> Result<Entry, Error> {
    let payload = match record.form() {
        Form::NotUnderstood(_) => None,
        Form::Understood(operation) => {
            match decode(operation).map_err(|source| Error::InvalidPayload {
                operation: record.id(),
                source,
            })? {
                Decoded::NotUnderstood => None,
                Decoded::Understood(payload) => {
                    if names_other_entity(&payload, entity) {
                        return Err(Error::TargetsOtherEntity(record.id()));
                    }
                    Some(payload)
                }
            }
        }
    };
    Ok(Entry { record, payload })
}

fn names_other_entity(payload: &Payload, entity: EntityId) -> bool {
    match payload {
        Payload::Conflict(conflict) if matches!(conflict.kind, ConflictKind::Concurrent { .. }) => {
            conflict
                .targets
                .iter()
                .any(|target| target.entity != entity)
        }
        Payload::Resolve(resolve) => match &resolve.resolution {
            Resolution::Sets { entity: target, .. } => *target != entity,
            Resolution::Closes(_) => false,
        },
        _ => false,
    }
}

/// Spec 7.2 rules 7 and 8: what `resolves`, and the parents and base of a
/// concurrent conflict, name must be in the log.
fn check_references(entries: &[Entry]) -> Result<(), Error> {
    let ids: BTreeSet<OpId> = entries.iter().map(|entry| entry.record().id()).collect();
    let conflicts: BTreeSet<OpId> = entries
        .iter()
        .filter(|entry| op_name(entry.record()) == "conflict")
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
        if let Some((_, Payload::Conflict(conflict))) = entry.understood()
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
