use std::collections::BTreeSet;

use trail_id::{EntityId, OpId};
use trail_jcs::SpecInt;
use trail_nonce::Nonce;
use trail_object_id::ObjectId;

use crate::{CanonicalObject, Error, Timestamp};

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

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u64)]
pub(crate) enum Revision {
    Original = 1,
    Import = 2,
}

impl Revision {
    pub(crate) fn from_number(number: u64) -> Option<Self> {
        [Self::Original, Self::Import]
            .into_iter()
            .find(|revision| revision.number() == number)
    }

    pub(crate) fn number(self) -> u64 {
        self as u64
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

    pub(crate) fn revision(&self) -> Revision {
        match self {
            Self::Command | Self::ManualEdit | Self::Merge => Revision::Original,
            Self::Import => Revision::Import,
        }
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

/// The Git snapshot and path that supplied a task or project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportProvenance {
    commit: ObjectId,
    path: String,
}

impl ImportProvenance {
    pub fn new(commit: ObjectId, path: &str) -> Result<Self, Error> {
        if path.split('/').any(|part| matches!(part, "" | "." | ".."))
            || path.chars().any(char::is_control)
        {
            return Err(Error::WrongForm {
                member: "provenance.path",
                expected: "a path relative to the source commit's root, without control characters",
            });
        }
        Ok(Self {
            commit,
            path: path.to_owned(),
        })
    }

    pub fn commit(&self) -> ObjectId {
        self.commit
    }

    pub fn path(&self) -> &str {
        &self.path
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

pub struct OperationData {
    pub lamport: SpecInt,
    pub resolves: BTreeSet<OpId>,
    pub ts: Timestamp,
    pub payload: CanonicalObject,
}

/// A change with a valid envelope. Its payload is decoded by the log reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operation {
    entity_type: EntityType,
    kind: OpKind,
    subject: Subject,
    origin: Origin,
    lamport: SpecInt,
    resolves: Vec<OpId>,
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
        Ok(Self {
            entity_type,
            kind,
            subject,
            origin,
            lamport: data.lamport,
            resolves: data.resolves.into_iter().collect(),
            ts: data.ts,
            payload: data.payload,
        })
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
        &self.resolves
    }
}
