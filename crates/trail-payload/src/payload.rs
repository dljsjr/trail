use std::collections::BTreeMap;

use trail_id::{EntityId, OpId};
use trail_jcs::Value;

use crate::{FieldName, RelationType};

#[derive(Debug, Clone, PartialEq)]
pub enum Payload {
    Create(Create),
    SetField { field: FieldName, value: Value },
    UnsetField { field: FieldName },
    SetBody(String),
    AddRelation(Relation),
    RemoveRelation(Relation),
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

/// Where a task is (storage spec 5.2). The kind is a string: the schema
/// is not checked here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub kind: String,
    pub parent: Option<EntityId>,
    pub project: EntityId,
}

/// A part of an entity (storage spec 4.8).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Field(FieldName),
    Body,
    Relation(Relation),
}

/// What a part holds (storage spec 4.8). A field may have no value.
#[derive(Debug, Clone, PartialEq)]
pub enum PartValue {
    Field(Option<Value>),
    Body(String),
    Relation(bool),
}

impl PartValue {
    /// The value of a field that holds `value`, or has none.
    pub fn field(value: Option<&Value>) -> Self {
        PartValue::Field(value.cloned())
    }
}

/// A part of an entity, named by a resolve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub entity: EntityId,
    pub part: Part,
}

/// What an operation sets a part to (storage spec 4.8).
#[derive(Debug, Clone, PartialEq)]
pub enum Assignment {
    Field { field: FieldName, value: Value },
    UnsetField(FieldName),
    Body(String),
    Relation { relation: Relation, present: bool },
}

impl Assignment {
    pub fn part(&self) -> Part {
        match self {
            Assignment::Field { field, .. } | Assignment::UnsetField(field) => {
                Part::Field(field.clone())
            }
            Assignment::Body(_) => Part::Body,
            Assignment::Relation { relation, .. } => Part::Relation(relation.clone()),
        }
    }
}

impl From<Assignment> for PartValue {
    fn from(assignment: Assignment) -> Self {
        match assignment {
            Assignment::Field { value, .. } => PartValue::Field(Some(value)),
            Assignment::UnsetField(_) => PartValue::Field(None),
            Assignment::Body(body) => PartValue::Body(body),
            Assignment::Relation { present, .. } => PartValue::Relation(present),
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(try_from = "String")]
pub(crate) enum ConflictKind {
    Concurrent,
}

impl ConflictKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Concurrent => "concurrent",
        }
    }
}

impl TryFrom<String> for ConflictKind {
    type Error = String;

    fn try_from(word: String) -> Result<Self, Self::Error> {
        let kind = Self::Concurrent;
        if word == kind.as_str() {
            Ok(kind)
        } else {
            Err(format!(
                "Expected `{}` as the conflict kind, not `{}`",
                kind.as_str(),
                word.escape_debug()
            ))
        }
    }
}

/// A recorded disagreement (storage spec 4.9). It changes no part.
#[derive(Debug, Clone, PartialEq)]
pub struct Conflict {
    pub parents: Vec<OpId>,
    pub base: OpId,
    pub part: ConflictPart,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConflictPart {
    Field(FieldName),
    Body,
}

impl From<&ConflictPart> for Part {
    fn from(part: &ConflictPart) -> Self {
        match part {
            ConflictPart::Field(name) => Self::Field(name.clone()),
            ConflictPart::Body => Self::Body,
        }
    }
}

/// The payload of a `resolve` (storage spec 4.10).
#[derive(Debug, Clone, PartialEq)]
pub struct Resolve {
    pub parents: Vec<OpId>,
    pub targets: Vec<Target>,
}

impl Payload {
    /// The value this payload gives the field. The outer option is absent
    /// when the operation does not set the field at all.
    pub fn field_value(&self, name: &FieldName) -> Option<Option<Value>> {
        match self {
            Payload::Create(create) => Some(create.fields.get(name).cloned()),
            Payload::SetField { field, value } if field == name => Some(Some(value.clone())),
            Payload::UnsetField { field } if field == name => Some(None),
            _ => None,
        }
    }

    pub fn body_value(&self) -> Option<String> {
        match self {
            Payload::Create(create) => Some(create.body.clone()),
            _ => match self.assignment()? {
                Assignment::Body(body) => Some(body),
                _ => None,
            },
        }
    }

    /// The value that this payload gives `part`, if it sets it. A `create`
    /// sets every part that its type has to its initial value.
    pub fn value_for(&self, part: &Part) -> Option<PartValue> {
        match part {
            Part::Field(name) => self.field_value(name).map(PartValue::Field),
            Part::Body => self.body_value().map(PartValue::Body),
            Part::Relation(wanted) => match self {
                Payload::Create(_) => Some(PartValue::Relation(false)),
                _ => match self.assignment()? {
                    Assignment::Relation { relation, present } if relation == *wanted => {
                        Some(PartValue::Relation(present))
                    }
                    _ => None,
                },
            },
        }
    }

    /// The part this payload sets, and its new value (storage spec 4.8). A
    /// `create` sets every part. A `conflict` or `resolve` sets none.
    pub fn assignment(&self) -> Option<Assignment> {
        match self {
            Payload::SetField { field, value } => Some(Assignment::Field {
                field: field.clone(),
                value: value.clone(),
            }),
            Payload::UnsetField { field } => Some(Assignment::UnsetField(field.clone())),
            Payload::SetBody(body) => Some(Assignment::Body(body.clone())),
            Payload::AddRelation(relation) => Some(Assignment::Relation {
                relation: relation.clone(),
                present: true,
            }),
            Payload::RemoveRelation(relation) => Some(Assignment::Relation {
                relation: relation.clone(),
                present: false,
            }),
            Payload::Create(_) | Payload::Conflict(_) | Payload::Resolve(_) => None,
        }
    }
}
