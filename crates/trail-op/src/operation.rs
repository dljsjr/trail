use trail_id::{EntityId, OpId};
use trail_nonce::Nonce;

use crate::CanonicalObject;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityType {
    Task,
    Project,
    Identity,
}

impl EntityType {
    pub const ALL: [Self; 3] = [Self::Task, Self::Project, Self::Identity];

    pub fn as_str(&self) -> &'static str {
        match self {
            EntityType::Task => "task",
            EntityType::Project => "project",
            EntityType::Identity => "identity",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|entity_type| entity_type.as_str() == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpKind {
    Create,
    SetField,
    SetBody,
    AddRelation,
    RemoveRelation,
    Move,
    Conflict,
    Resolve,
}

impl OpKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            OpKind::Create => "create",
            OpKind::SetField => "set_field",
            OpKind::SetBody => "set_body",
            OpKind::AddRelation => "add_relation",
            OpKind::RemoveRelation => "remove_relation",
            OpKind::Move => "move",
            OpKind::Conflict => "conflict",
            OpKind::Resolve => "resolve",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        [
            OpKind::Create,
            OpKind::SetField,
            OpKind::SetBody,
            OpKind::AddRelation,
            OpKind::RemoveRelation,
            OpKind::Move,
            OpKind::Conflict,
            OpKind::Resolve,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == name)
    }
}

/// How an operation was made (storage spec 3.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Command,
    ManualEdit,
    Merge,
}

impl Source {
    pub fn as_str(&self) -> &str {
        match self {
            Source::Command => "command",
            Source::ManualEdit => "manual_edit",
            Source::Merge => "merge",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        match name {
            "command" => Some(Source::Command),
            "manual_edit" => Some(Source::ManualEdit),
            "merge" => Some(Source::Merge),
            _ => None,
        }
    }
}

/// A change with a valid envelope. Its payload is decoded by the log reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operation {
    pub entity_type: EntityType,
    pub kind: OpKind,
    pub entity: Option<EntityId>,
    pub lamport: u64,
    pub resolves: Vec<OpId>,
    pub nonce: Option<Nonce>,
    pub ts: u64,
    pub author: Option<EntityId>,
    pub source: Source,
    pub payload: CanonicalObject,
}
