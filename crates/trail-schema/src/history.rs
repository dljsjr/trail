use std::collections::BTreeMap;

use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_log::Log;
use trail_op::{EntityType, OrderedRecords, RecordOrderError};
use trail_payload::{ConflictPart, FieldName, Part, Payload, RelationType};

use crate::{Schema, UNASSIGNED, fields};

#[derive(Debug, thiserror::Error)]
pub enum LogError {
    #[error(transparent)]
    Structure(#[from] trail_log::Error),
    #[error("The reserved `UNASSIGNED` identity can't have a history")]
    ReservedEntity,
    #[error("Change {operation} names the reserved `UNASSIGNED` identity as its author")]
    ReservedAuthor { operation: OpId },
    #[error("Change {operation} refers to missing {kind} {target}", kind = .kind.as_str())]
    MissingReference {
        operation: OpId,
        kind: EntityType,
        target: EntityId,
    },
    #[error("Change {operation} has invalid data")]
    InvalidOperation {
        operation: OpId,
        #[source]
        source: FieldError,
    },
}

impl From<RecordOrderError> for LogError {
    fn from(error: RecordOrderError) -> Self {
        Self::Structure(error.into())
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum FieldError {
    #[error("Unknown field `{0}`")]
    Unknown(FieldName),
    #[error("The initial value of field `{0}` is missing")]
    Missing(FieldName),
    #[error("Field `{0}` can't be unset")]
    Required(FieldName),
    #[error("Field `{field}` must be {expected}")]
    WrongForm {
        field: FieldName,
        expected: fields::Form,
    },
    #[error("Unknown task kind `{}`", .0.escape_debug())]
    UnknownKind(String),
    #[error("Unknown relation type `{0}`")]
    UnknownRelation(RelationType),
}

#[derive(Debug)]
struct Reference {
    operation: OpId,
    kind: EntityType,
    target: EntityId,
}

/// A complete history with valid field values and references.
#[derive(Debug)]
pub struct History {
    log: Log,
    identities: BTreeMap<OpId, Vec<(FieldName, EntityId)>>,
}

impl History {
    pub fn log(&self) -> &Log {
        &self.log
    }

    /// The ID set by this operation's identity field, including `UNASSIGNED`.
    pub fn identity_value(&self, operation: OpId, field: &FieldName) -> Option<EntityId> {
        self.identities
            .get(&operation)?
            .iter()
            .find_map(|(name, id)| (name == field).then_some(*id))
    }
}

/// A history with valid field values. The named entities still need to exist
/// in the tree from which the history was read.
#[derive(Debug)]
pub struct CheckedLog {
    history: History,
    references: Vec<Reference>,
}

impl CheckedLog {
    pub fn log(&self) -> &Log {
        self.history.log()
    }

    pub fn check_references(
        self,
        mut contains: impl FnMut(EntityType, EntityId) -> bool,
    ) -> Result<History, LogError> {
        for Reference {
            operation,
            kind,
            target,
        } in self.references
        {
            if !contains(kind, target) {
                return Err(LogError::MissingReference {
                    operation,
                    kind,
                    target,
                });
            }
        }
        Ok(self.history)
    }
}

struct EntryProof<'a> {
    operation: OpId,
    references: &'a mut Vec<Reference>,
    identities: &'a mut BTreeMap<OpId, Vec<(FieldName, EntityId)>>,
}

impl EntryProof<'_> {
    fn reference(&mut self, kind: EntityType, target: EntityId) {
        self.references.push(Reference {
            operation: self.operation,
            kind,
            target,
        });
    }

    fn identity(&mut self, name: &FieldName, id: EntityId) {
        self.identities
            .entry(self.operation)
            .or_default()
            .push((name.clone(), id));
        if id != UNASSIGNED {
            self.reference(EntityType::Identity, id);
        }
    }
}

impl Schema {
    pub fn read_log(
        &self,
        entity_type: EntityType,
        entity: EntityId,
        records: OrderedRecords,
    ) -> Result<CheckedLog, LogError> {
        if entity == UNASSIGNED {
            return Err(LogError::ReservedEntity);
        }
        self.check_entries(Log::at(entity_type, entity, records)?, None)
    }

    /// Checks only the additions to a history read with this schema. The
    /// candidate tree must keep every entity in the base tree.
    pub fn append_log(
        &self,
        base: &History,
        added: OrderedRecords,
    ) -> Result<CheckedLog, LogError> {
        self.check_entries(base.log().appended(added)?, Some(base))
    }

    fn check_entries(&self, log: Log, base: Option<&History>) -> Result<CheckedLog, LogError> {
        let (start, mut identities) = base.map_or_else(
            || (0, BTreeMap::new()),
            |base| (base.log().entries().len(), base.identities.clone()),
        );
        let mut references = Vec::new();
        for entry in log.entries().iter().skip(start) {
            let operation = entry.record().id();
            let mut proof = EntryProof {
                operation,
                references: &mut references,
                identities: &mut identities,
            };
            if let Some(author) = entry.record().operation().origin().author() {
                if author == UNASSIGNED {
                    return Err(LogError::ReservedAuthor { operation });
                }
                proof.reference(EntityType::Identity, author);
            }
            self.check_payload(log.entity_type(), entry.payload(), &mut proof)
                .map_err(|source| LogError::InvalidOperation { operation, source })?;
        }
        Ok(CheckedLog {
            history: History { log, identities },
            references,
        })
    }

    fn check_payload(
        &self,
        entity_type: EntityType,
        payload: &Payload,
        proof: &mut EntryProof<'_>,
    ) -> Result<(), FieldError> {
        match payload {
            Payload::Create(create) => {
                if let Some(placement) = &create.placement {
                    if self.stored_task_kind(&placement.kind).is_none() {
                        return Err(FieldError::UnknownKind(placement.kind.clone()));
                    }
                    proof.reference(EntityType::Project, placement.project);
                    if let Some(parent) = placement.parent {
                        proof.reference(EntityType::Task, parent);
                    }
                }
                for (field, value) in &create.fields {
                    self.check_field(entity_type, field, value, proof)?;
                }
                if let Some(field) = fields::for_type(entity_type)
                    .iter()
                    .find(|field| field.required && !create.fields.contains_key(&field.name))
                {
                    return Err(FieldError::Missing(field.name.clone()));
                }
                Ok(())
            }
            Payload::SetField { field, value } => {
                self.check_field(entity_type, field, value, proof)
            }
            Payload::UnsetField { field } => check_unset(entity_type, field),
            Payload::AddRelation(relation) | Payload::RemoveRelation(relation) => {
                self.check_relation(&relation.relation)?;
                proof.reference(EntityType::Task, relation.peer);
                Ok(())
            }
            Payload::Conflict(conflict) => match &conflict.part {
                ConflictPart::Body => Ok(()),
                ConflictPart::Field(field) => known_field(entity_type, field).map(|_| ()),
            },
            Payload::Resolve(resolve) => {
                resolve
                    .targets
                    .iter()
                    .try_for_each(|target| match &target.part {
                        Part::Field(field) => known_field(entity_type, field).map(|_| ()),
                        Part::Relation(relation) => self.check_relation(&relation.relation),
                        Part::Body => Ok(()),
                    })
            }
            Payload::SetBody(_) => Ok(()),
        }
    }

    fn check_relation(&self, relation: &RelationType) -> Result<(), FieldError> {
        if self.relation_types().contains(relation) {
            Ok(())
        } else {
            Err(FieldError::UnknownRelation(relation.clone()))
        }
    }

    fn check_field(
        &self,
        entity_type: EntityType,
        field: &FieldName,
        value: &Value,
        proof: &mut EntryProof<'_>,
    ) -> Result<(), FieldError> {
        let entry = known_field(entity_type, field)?;
        let value = entry
            .form
            .check(self, value)
            .ok_or_else(|| FieldError::WrongForm {
                field: field.clone(),
                expected: entry.form,
            })?;
        if let fields::CheckedValue::Identity(id) = value {
            proof.identity(field, id);
        }
        Ok(())
    }
}

fn check_unset(entity_type: EntityType, field: &FieldName) -> Result<(), FieldError> {
    if known_field(entity_type, field)?.required {
        Err(FieldError::Required(field.clone()))
    } else {
        Ok(())
    }
}

fn known_field(
    entity_type: EntityType,
    field: &FieldName,
) -> Result<&'static fields::Field, FieldError> {
    fields::find(entity_type, field.as_str()).ok_or_else(|| FieldError::Unknown(field.clone()))
}
