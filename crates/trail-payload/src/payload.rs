use std::collections::BTreeMap;

use trail_id::{EntityId, OpId};
use trail_jcs::{Object, Value};
use trail_name::TypeName;

use crate::{FieldName, RelationType};

#[derive(Debug, PartialEq)]
pub enum Decoded {
    Understood(Payload),
    NotUnderstood,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Payload {
    Create(Create),
    SetField { field: FieldName, value: Value },
    SetBody(String),
    AddRelation(Relation),
    RemoveRelation(Relation),
    Move(Placement),
    Conflict(Conflict),
    Resolve(Resolve),
}

/// The initial value of every part (storage spec 4.3). A missing body is the
/// empty body. Which fields a type requires is not checked here.
#[derive(Debug, Clone, PartialEq)]
pub struct Create {
    pub fields: BTreeMap<FieldName, Value>,
    pub body: String,
    pub placement: Option<Placement>,
}

/// A relation from the entity that holds it to `peer` (storage spec 4.6).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Relation {
    pub relation: RelationType,
    pub peer: EntityId,
}

/// Where a task is (storage spec 5.2). The kind is a string: the vocabulary
/// is not checked here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub kind: String,
    pub parent: Option<EntityId>,
    pub project: EntityId,
}

/// A part of an entity (storage spec 4.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Field(FieldName),
    Body,
    Relation(Relation),
    Placement,
}

/// A part of an entity, named by a conflict or a resolve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub entity: EntityId,
    pub part: Part,
}

/// What an operation sets a part to (storage spec 4.8).
#[derive(Debug, Clone, PartialEq)]
pub enum Assignment {
    Field { field: FieldName, value: Value },
    Body(String),
    Relation { relation: Relation, held: bool },
    Placement(Placement),
}

/// A recorded disagreement (storage spec 4.9). It changes no part.
#[derive(Debug, Clone, PartialEq)]
pub struct Conflict {
    pub kind: ConflictKind,
    pub parents: Vec<OpId>,
    pub targets: Vec<Target>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConflictKind {
    Concurrent { base: OpId },
    Rule { rule: String },
    Other { kind: TypeName, metadata: Object },
}

/// The payload of a `resolve` (storage spec 4.10).
#[derive(Debug, Clone, PartialEq)]
pub struct Resolve {
    pub parents: Vec<OpId>,
    pub resolution: Resolution,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Resolution {
    /// A resolve without a `value` changes no part.
    Closes(Vec<Target>),
    /// A resolve with a `value` sets the one part that it targets.
    Sets {
        entity: EntityId,
        assignment: Assignment,
    },
}

impl Payload {
    /// The part this payload sets, and its new value (storage spec 4.8). A
    /// `create` sets every part, and a `conflict` or a `resolve` without a
    /// value sets none.
    pub fn assignment(&self) -> Option<Assignment> {
        match self {
            Payload::SetField { field, value } => Some(Assignment::Field {
                field: field.clone(),
                value: value.clone(),
            }),
            Payload::SetBody(body) => Some(Assignment::Body(body.clone())),
            Payload::AddRelation(relation) => Some(Assignment::Relation {
                relation: relation.clone(),
                held: true,
            }),
            Payload::RemoveRelation(relation) => Some(Assignment::Relation {
                relation: relation.clone(),
                held: false,
            }),
            Payload::Move(placement) => Some(Assignment::Placement(placement.clone())),
            Payload::Resolve(Resolve {
                resolution: Resolution::Sets { assignment, .. },
                ..
            }) => Some(assignment.clone()),
            Payload::Create(_) | Payload::Conflict(_) | Payload::Resolve(_) => None,
        }
    }
}
