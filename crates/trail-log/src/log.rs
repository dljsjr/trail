use std::collections::{BTreeMap, BTreeSet};

use trail_id::EntityId;
use trail_op::{EntityType, OpKind, OrderedRecords, Record, Timestamp};
use trail_payload::{Create, Payload, Placement, decode, decode_create, decode_task_create};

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
        Self::read(entity_type, None, OrderedRecords::new(records)?)
    }

    /// Reads a complete history from the directory for `entity`.
    pub fn at(
        entity_type: EntityType,
        entity: EntityId,
        records: OrderedRecords,
    ) -> Result<Self, Error> {
        Self::read(entity_type, Some(entity), records)
    }

    /// Reads a task, lending its create with its required placement to the
    /// caller. The initial result leaves with the log only if the log is valid.
    pub fn at_task<T>(
        entity: EntityId,
        records: OrderedRecords,
        initial: impl FnOnce(&Record, &Create<Placement>) -> T,
    ) -> Result<(Self, T), Error> {
        Self::build(EntityType::Task, Some(entity), records, |record| {
            let create = decode_task_create(&record.operation().payload)?;
            let checked_create = initial(record, &create);
            Ok((Payload::Create(create.map_placement(Some)), checked_create))
        })
    }

    /// Reads a log, lending its decoded create to the caller before retaining
    /// it. The initial result leaves with the log only if the log is valid.
    pub fn at_with_create<T>(
        entity_type: EntityType,
        entity: EntityId,
        records: OrderedRecords,
        initial: impl FnOnce(&Record, &Create) -> T,
    ) -> Result<(Self, T), Error> {
        Self::build(entity_type, Some(entity), records, |record| {
            let create = decode_create(entity_type, &record.operation().payload)?;
            let initial = initial(record, &create);
            Ok((Payload::Create(create), initial))
        })
    }

    fn read(
        entity_type: EntityType,
        location: Option<EntityId>,
        records: OrderedRecords,
    ) -> Result<Self, Error> {
        let (log, ()) = Self::build(entity_type, location, records, |record| {
            Ok((decode(record.operation())?, ()))
        })?;
        Ok(log)
    }

    fn build<T>(
        entity_type: EntityType,
        location: Option<EntityId>,
        records: OrderedRecords,
        initial: impl FnOnce(&Record) -> Result<(Payload, T), trail_payload::Error>,
    ) -> Result<(Self, T), Error> {
        let (first, changes) = records.into_parts();
        if *first.operation().kind() != OpKind::Create {
            return Err(Error::FirstNotCreate(first.id()));
        }
        let entity = location.unwrap_or_else(|| EntityId::from(first.id()));
        check_record_location(entity_type, entity, &first)?;
        let created_at = first.operation().ts;
        let (payload, initial) = initial(&first).map_err(|source| Error::InvalidPayload {
            operation: first.id(),
            source,
        })?;
        let mut entries = Vec::with_capacity(1 + changes.len());
        entries.push(Entry {
            record: first,
            payload,
        });
        let mut log = Self {
            entity,
            entity_type,
            entries,
            conflicts: Vec::new(),
            created_at,
            updated_at: created_at,
        };
        log.push_changes(changes)?;
        log.conflicts = check_references(&log.entries, 0, log.conflicts)?;
        Ok((log, initial))
    }

    /// Checks a strictly later suffix without reinterpreting the existing log.
    pub fn appended(&self, records: OrderedRecords) -> Result<Self, Error> {
        let first = records.first();
        if self
            .entries
            .last()
            .is_some_and(|last| last.record().log_order() >= first.log_order())
        {
            return Err(Error::NotAfterLog(first.id()));
        }
        let mut log = self.clone();
        let start = log.entries.len();
        log.push_changes(records)?;
        log.conflicts = check_references(&log.entries, start, log.conflicts)?;
        Ok(log)
    }

    fn push_changes(&mut self, records: impl IntoIterator<Item = Record>) -> Result<(), Error> {
        for record in records {
            if *record.operation().kind() == OpKind::Create {
                return Err(Error::SecondCreate(record.id()));
            }
            check_record_location(self.entity_type, self.entity, &record)?;
            self.updated_at = self.updated_at.max(record.operation().ts);
            self.entries.push(entry(record)?);
        }
        Ok(())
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

fn check_references(
    entries: &[Entry],
    start: usize,
    mut conflicts: Vec<Evidence>,
) -> Result<Vec<Evidence>, Error> {
    let mut by_id = None;
    let mut resolved_ids = BTreeSet::new();
    for (position, entry) in entries.iter().enumerate().skip(start) {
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
