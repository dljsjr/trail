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

/// The initial value of every part. A missing body is the empty body. Which
/// fields a type requires is not checked here.
#[derive(Debug, Clone, PartialEq)]
pub struct Create<P = Option<Placement>> {
    pub fields: BTreeMap<FieldName, Value>,
    pub body: String,
    pub placement: P,
}

impl<P> Create<P> {
    pub fn map_placement<Q>(self, place: impl FnOnce(P) -> Q) -> Create<Q> {
        Create {
            fields: self.fields,
            body: self.body,
            placement: place(self.placement),
        }
    }
}

/// A relation from the entity that holds it to `peer`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Relation {
    pub relation: RelationType,
    pub peer: EntityId,
}

/// Where a task is. The kind is a string: the schema is not checked here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub kind: String,
    pub parent: Option<EntityId>,
    pub project: EntityId,
}

/// A part of an entity.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Field(FieldName),
    Body,
    Relation(Relation),
}

/// What a part holds. A field may have no value.
#[derive(Debug, Clone, PartialEq)]
pub enum PartValue<F = Value, B = String> {
    Field(Option<F>),
    Body(B),
    Relation(bool),
}

pub type PartValueRef<'a> = PartValue<&'a Value, &'a str>;

impl From<PartValueRef<'_>> for PartValue {
    fn from(value: PartValueRef<'_>) -> Self {
        match value {
            PartValueRef::Field(value) => Self::Field(value.cloned()),
            PartValueRef::Body(body) => Self::Body(body.to_owned()),
            PartValueRef::Relation(present) => Self::Relation(present),
        }
    }
}

/// A part of an entity, named by a resolve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub entity: EntityId,
    pub part: Part,
}

/// What an operation sets a part to.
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

/// A setting whose data remains in the payload.
#[derive(Debug, Clone, Copy)]
pub enum AssignmentRef<'a> {
    Field {
        field: &'a FieldName,
        value: Option<&'a Value>,
    },
    Body(&'a str),
    Relation {
        relation: &'a Relation,
        present: bool,
    },
}

impl AssignmentRef<'_> {
    pub fn part(self) -> Part {
        match self {
            Self::Field { field, .. } => Part::Field(field.clone()),
            Self::Body(_) => Part::Body,
            Self::Relation { relation, .. } => Part::Relation(relation.clone()),
        }
    }
}

impl From<AssignmentRef<'_>> for Assignment {
    fn from(setting: AssignmentRef<'_>) -> Self {
        match setting {
            AssignmentRef::Field {
                field,
                value: Some(value),
            } => Self::Field {
                field: field.clone(),
                value: value.clone(),
            },
            AssignmentRef::Field { field, value: None } => Self::UnsetField(field.clone()),
            AssignmentRef::Body(body) => Self::Body(body.to_owned()),
            AssignmentRef::Relation { relation, present } => Self::Relation {
                relation: relation.clone(),
                present,
            },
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

/// A recorded disagreement. It changes no part.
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

/// The payload of a `resolve`. It changes no part.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolve {
    pub parents: Vec<OpId>,
    pub targets: Vec<Target>,
}

impl Payload {
    /// The value this payload gives the field. The outer option is absent
    /// when the operation does not set the field at all.
    pub fn field_value(&self, name: &FieldName) -> Option<Option<&Value>> {
        match self {
            Payload::Create(create) => Some(create.fields.get(name)),
            Payload::SetField { field, value } if field == name => Some(Some(value)),
            Payload::UnsetField { field } if field == name => Some(None),
            _ => None,
        }
    }

    pub fn body_value(&self) -> Option<&str> {
        match self {
            Payload::Create(create) => Some(&create.body),
            Payload::SetBody(body) => Some(body),
            _ => None,
        }
    }

    /// The value that this payload gives `part`, if it sets it. A `create`
    /// sets every part that its type has to its initial value.
    pub fn value_for(&self, part: &Part) -> Option<PartValueRef<'_>> {
        match part {
            Part::Field(name) => self.field_value(name).map(PartValue::Field),
            Part::Body => self.body_value().map(PartValue::Body),
            Part::Relation(wanted) => match self {
                Payload::Create(_) => Some(PartValue::Relation(false)),
                _ => match self.assignment_ref()? {
                    AssignmentRef::Relation { relation, present } if relation == wanted => {
                        Some(PartValue::Relation(present))
                    }
                    _ => None,
                },
            },
        }
    }

    pub fn assignment(&self) -> Option<Assignment> {
        self.assignment_ref().map(Assignment::from)
    }

    /// The part a setter changes, and its new value. Creates, conflicts, and
    /// resolves are not setters.
    pub fn assignment_ref(&self) -> Option<AssignmentRef<'_>> {
        match self {
            Payload::SetField { field, value } => Some(AssignmentRef::Field {
                field,
                value: Some(value),
            }),
            Payload::UnsetField { field } => Some(AssignmentRef::Field { field, value: None }),
            Payload::SetBody(body) => Some(AssignmentRef::Body(body)),
            Payload::AddRelation(relation) => Some(AssignmentRef::Relation {
                relation,
                present: true,
            }),
            Payload::RemoveRelation(relation) => Some(AssignmentRef::Relation {
                relation,
                present: false,
            }),
            Payload::Create(_) | Payload::Conflict(_) | Payload::Resolve(_) => None,
        }
    }
}
