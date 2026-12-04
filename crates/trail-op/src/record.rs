use trail_id::{EntityId, OpId};

use crate::{EntityType, Error, Operation, parse};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub(crate) bytes: Vec<u8>,
    pub(crate) id: OpId,
    pub(crate) operation: Operation,
}

impl Record {
    /// Reads a stored record with a supported, valid envelope (spec §§3, 15.2).
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        parse::record(bytes)
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn id(&self) -> OpId {
        self.id
    }

    pub fn operation(&self) -> &Operation {
        &self.operation
    }

    pub fn entity(&self) -> EntityId {
        self.operation
            .subject()
            .entity()
            .unwrap_or_else(|| self.id.into())
    }

    pub fn entity_type(&self) -> EntityType {
        self.operation.entity_type()
    }

    pub fn lamport(&self) -> u64 {
        self.operation.lamport().get()
    }

    /// The place of this record in a log: by Lamport time, then by ID (storage
    /// spec 7.1).
    pub fn log_order(&self) -> (u64, OpId) {
        (self.lamport(), self.id)
    }

    pub fn resolves(&self) -> &[OpId] {
        self.operation.resolves()
    }
}
