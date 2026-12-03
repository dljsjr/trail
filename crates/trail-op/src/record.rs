use trail_id::{EntityId, OpId};
use trail_name_grammar::TypeName;

use crate::{Error, Operation, parse};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub(crate) bytes: Vec<u8>,
    pub(crate) id: OpId,
    pub(crate) form: Form,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Form {
    Understood(Operation),
    NotUnderstood(Foreign),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Foreign {
    pub v: u64,
    pub entity_type: TypeName,
    pub op: String,
    pub entity: Option<EntityId>,
    pub lamport: u64,
    pub resolves: Vec<OpId>,
}

impl Record {
    /// Reads a stored record: canonical I-JSON that holds a valid envelope
    /// (storage spec 3.1, 3.2, 15.2).
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        parse::record(bytes)
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn id(&self) -> OpId {
        self.id
    }

    pub fn form(&self) -> &Form {
        &self.form
    }

    /// The entity whose log holds this record: `entity`, or the record's own
    /// id for a `create` (storage spec 3.1, rule 4).
    pub fn entity(&self) -> EntityId {
        let entity = match &self.form {
            Form::Understood(operation) => operation.entity,
            Form::NotUnderstood(foreign) => foreign.entity,
        };
        entity.unwrap_or_else(|| self.id.into())
    }

    pub fn entity_type(&self) -> &str {
        match &self.form {
            Form::Understood(operation) => operation.entity_type.as_str(),
            Form::NotUnderstood(foreign) => foreign.entity_type.as_str(),
        }
    }

    pub fn lamport(&self) -> u64 {
        match &self.form {
            Form::Understood(operation) => operation.lamport,
            Form::NotUnderstood(foreign) => foreign.lamport,
        }
    }

    pub fn resolves(&self) -> &[OpId] {
        match &self.form {
            Form::Understood(operation) => &operation.resolves,
            Form::NotUnderstood(foreign) => &foreign.resolves,
        }
    }
}
