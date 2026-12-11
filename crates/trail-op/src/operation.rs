use std::collections::BTreeSet;

use trail_id::{EntityId, OpId};
use trail_jcs::SpecInt;
use trail_nonce::Nonce;

use crate::{CanonicalObject, Error, ImportProvenance, Timestamp};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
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
    UnsetField,
    SetBody,
    AddRelation,
    RemoveRelation,
    Conflict,
    Resolve,
}

impl OpKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            OpKind::Create => "create",
            OpKind::SetField => "set_field",
            OpKind::UnsetField => "unset_field",
            OpKind::SetBody => "set_body",
            OpKind::AddRelation => "add_relation",
            OpKind::RemoveRelation => "remove_relation",
            OpKind::Conflict => "conflict",
            OpKind::Resolve => "resolve",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        [
            OpKind::Create,
            OpKind::SetField,
            OpKind::UnsetField,
            OpKind::SetBody,
            OpKind::AddRelation,
            OpKind::RemoveRelation,
            OpKind::Conflict,
            OpKind::Resolve,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == name)
    }
}

/// An operation on an existing entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    SetField,
    UnsetField,
    SetBody,
    AddRelation,
    RemoveRelation,
    Conflict,
    Resolve,
}

impl From<ChangeKind> for OpKind {
    fn from(kind: ChangeKind) -> Self {
        match kind {
            ChangeKind::SetField => Self::SetField,
            ChangeKind::UnsetField => Self::UnsetField,
            ChangeKind::SetBody => Self::SetBody,
            ChangeKind::AddRelation => Self::AddRelation,
            ChangeKind::RemoveRelation => Self::RemoveRelation,
            ChangeKind::Conflict => Self::Conflict,
            ChangeKind::Resolve => Self::Resolve,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u64)]
pub enum Revision {
    Original = 1,
    Import = 2,
    TaskChanges = 3,
}

impl Revision {
    pub(crate) fn from_number(number: u64) -> Option<Self> {
        [Self::Original, Self::Import, Self::TaskChanges]
            .into_iter()
            .find(|revision| revision.number() == number)
    }

    pub(crate) fn number(self) -> u64 {
        self as u64
    }

    pub(crate) fn required(
        entity_type: EntityType,
        kind: &OpKind,
        source: Source,
        payload: &CanonicalObject,
    ) -> Self {
        if source == Source::Import {
            Self::Import
        } else if entity_type == EntityType::Task
            && kind == &OpKind::Create
            && payload.object().get("parent").is_some()
        {
            Self::TaskChanges
        } else {
            Self::Original
        }
    }
}

/// How an operation was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Command,
    ManualEdit,
    Merge,
    Import,
}

impl Source {
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        [Self::Command, Self::ManualEdit, Self::Merge, Self::Import]
            .into_iter()
            .find(|source| source.as_str() == name)
    }

    pub fn as_str(&self) -> &str {
        match self {
            Source::Command => "command",
            Source::ManualEdit => "manual_edit",
            Source::Merge => "merge",
            Source::Import => "import",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    Create,
    Change(EntityId),
}

impl Subject {
    pub fn entity(self) -> Option<EntityId> {
        match self {
            Self::Create => None,
            Self::Change(entity) => Some(entity),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Author {
    Identity(EntityId),
    ThisIdentity,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    Command {
        nonce: Nonce,
        author: Author,
    },
    ManualEdit {
        nonce: Nonce,
        author: Author,
    },
    Merge,
    Import {
        nonce: Nonce,
        author: EntityId,
        provenance: ImportProvenance,
    },
}

impl Origin {
    pub fn source(&self) -> Source {
        match self {
            Self::Command { .. } => Source::Command,
            Self::ManualEdit { .. } => Source::ManualEdit,
            Self::Merge => Source::Merge,
            Self::Import { .. } => Source::Import,
        }
    }

    pub fn nonce(&self) -> Option<Nonce> {
        match self {
            Self::Command { nonce, .. }
            | Self::ManualEdit { nonce, .. }
            | Self::Import { nonce, .. } => Some(*nonce),
            Self::Merge => None,
        }
    }

    pub fn author(&self) -> Option<EntityId> {
        match self {
            Self::Command {
                author: Author::Identity(id),
                ..
            }
            | Self::ManualEdit {
                author: Author::Identity(id),
                ..
            }
            | Self::Import { author: id, .. } => Some(*id),
            _ => None,
        }
    }

    pub fn provenance(&self) -> Option<&ImportProvenance> {
        match self {
            Self::Import { provenance, .. } => Some(provenance),
            _ => None,
        }
    }
}

pub struct OperationData<R = BTreeSet<OpId>> {
    pub lamport: SpecInt,
    pub resolves: R,
    pub ts: Timestamp,
    pub payload: CanonicalObject,
}

/// Strictly ascending conflict IDs, so each occurs at most once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ResolvedIds(Vec<OpId>);

impl ResolvedIds {
    /// A present wire member also has at least one ID.
    pub(crate) fn present(ids: Vec<OpId>) -> Option<Self> {
        (!ids.is_empty() && ids.windows(2).all(|pair| pair[0] < pair[1])).then_some(Self(ids))
    }
}

impl From<OperationData> for OperationData<ResolvedIds> {
    fn from(data: OperationData) -> Self {
        Self {
            lamport: data.lamport,
            resolves: ResolvedIds(data.resolves.into_iter().collect()),
            ts: data.ts,
            payload: data.payload,
        }
    }
}

/// A change with a valid envelope. Its payload is decoded by the log reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operation {
    revision: Revision,
    entity_type: EntityType,
    kind: OpKind,
    subject: Subject,
    origin: Origin,
    lamport: SpecInt,
    resolves: ResolvedIds,
    pub ts: Timestamp,
    pub payload: CanonicalObject,
}

impl Operation {
    pub fn new(
        entity_type: EntityType,
        kind: OpKind,
        subject: Subject,
        origin: Origin,
        data: OperationData,
    ) -> Result<Self, Error> {
        Self::with_ordered_resolves(
            Revision::required(entity_type, &kind, origin.source(), &data.payload),
            entity_type,
            kind,
            subject,
            origin,
            data.into(),
        )
    }

    pub(crate) fn with_ordered_resolves(
        revision: Revision,
        entity_type: EntityType,
        kind: OpKind,
        subject: Subject,
        origin: Origin,
        data: OperationData<ResolvedIds>,
    ) -> Result<Self, Error> {
        match (&kind, subject) {
            (OpKind::Create, Subject::Change(entity)) => {
                return Err(Error::CreateHasEntity(entity));
            }
            (OpKind::Create, Subject::Create) | (_, Subject::Change(_)) => {}
            (_, Subject::Create) => return Err(Error::ChangeHasNoEntity(kind)),
        }
        if matches!(origin, Origin::Import { .. })
            && !(kind == OpKind::Create
                && matches!(entity_type, EntityType::Task | EntityType::Project))
        {
            return Err(Error::ImportRequiresCreate);
        }
        if kind == OpKind::Resolve && !matches!(origin, Origin::Merge) {
            return Err(Error::ResolveRequiresMerge);
        }
        if !matches!(origin, Origin::Merge)
            && origin.author().is_none()
            && !(entity_type == EntityType::Identity && subject == Subject::Create)
        {
            return Err(Error::MissingMember("author"));
        }
        Ok(Self::from_parts(
            revision,
            entity_type,
            kind,
            subject,
            origin,
            data,
        ))
    }

    /// A deterministic change a merge writes on an existing entity.
    pub fn merge(
        entity_type: EntityType,
        entity: EntityId,
        kind: ChangeKind,
        data: OperationData,
    ) -> Self {
        Self::from_parts(
            Revision::Original,
            entity_type,
            kind.into(),
            Subject::Change(entity),
            Origin::Merge,
            data.into(),
        )
    }

    fn from_parts(
        revision: Revision,
        entity_type: EntityType,
        kind: OpKind,
        subject: Subject,
        origin: Origin,
        data: OperationData<ResolvedIds>,
    ) -> Self {
        Self {
            revision,
            entity_type,
            kind,
            subject,
            origin,
            lamport: data.lamport,
            resolves: data.resolves,
            ts: data.ts,
            payload: data.payload,
        }
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    pub fn entity_type(&self) -> EntityType {
        self.entity_type
    }
    pub fn kind(&self) -> &OpKind {
        &self.kind
    }
    pub fn subject(&self) -> Subject {
        self.subject
    }
    pub fn origin(&self) -> &Origin {
        &self.origin
    }
    pub fn lamport(&self) -> SpecInt {
        self.lamport
    }
    pub fn resolves(&self) -> &[OpId] {
        &self.resolves.0
    }
}
