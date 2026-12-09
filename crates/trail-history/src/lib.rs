//! A task's changes as shown.

use std::collections::BTreeMap;

use trail_entity::{Placement, Read, Task};
use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_log::Entry;
use trail_op::{ImportProvenance, Source, Timestamp};
use trail_payload::{Assignment, ConflictPart, Create, FieldName, Payload, RelationType};
use trail_schema::{History, TaskData};
use trail_views::{Error, FieldValue, Label, State};

/// One operation of a task's log.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub id: OpId,
    /// The payload kind as stored.
    pub op: String,
    /// The conflicts that the change closes.
    pub resolves: Vec<OpId>,
    pub envelope: Envelope,
    pub detail: Detail,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    pub source: Source,
    pub author: Option<Label>,
    pub time: Timestamp,
    pub provenance: Option<ImportProvenance>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Detail {
    /// The initial values of the parts, as the `create` set them.
    Created(Vec<Set>),
    /// The parts that the change sets.
    Sets(Vec<Set>),
    /// A recorded conflict, which sets nothing.
    Conflict(ConflictTarget),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictTarget {
    pub task: Label,
    pub part: ConflictPart,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Set {
    Field {
        name: FieldName,
        value: FieldValue,
    },
    UnsetField(FieldName),
    Body(String),
    Relation {
        relation: RelationType,
        peer: Label,
        present: bool,
    },
    Placement {
        project: Label,
        kind: String,
        parent: Option<Label>,
    },
}

/// The changes of `task` in log order, with things named as `state` names
/// them.
pub fn history(state: &State, task: &Read<Task>) -> Result<Vec<Change>, Error> {
    let reader = Reader {
        tasks: state.task_keys()?,
        identities: state.identity_labels(),
        placement: &task.entity.placement,
        history: &task.log,
        state,
    };
    task.log
        .log()
        .entries()
        .iter()
        .map(|entry| reader.change(entry))
        .collect()
}

/// Turns operations into changes that name things by their current labels.
struct Reader<'a> {
    state: &'a State,
    placement: &'a Placement,
    history: &'a History<TaskData>,
    tasks: BTreeMap<EntityId, String>,
    identities: BTreeMap<EntityId, String>,
}

impl Reader<'_> {
    fn change(&self, entry: &Entry) -> Result<Change, Error> {
        let record = entry.record();
        let operation = record.operation();
        Ok(Change {
            id: record.id(),
            op: operation.kind().as_str().to_owned(),
            resolves: record.resolves().to_vec(),
            envelope: Envelope {
                source: operation.origin().source(),
                author: operation
                    .origin()
                    .author()
                    .map(|id| Label::of(id, &self.identities)),
                time: operation.ts,
                provenance: operation.origin().provenance().cloned(),
            },
            detail: self.detail(record.id(), record.entity(), entry.payload())?,
        })
    }

    fn detail(
        &self,
        operation: OpId,
        entity: EntityId,
        payload: &Payload,
    ) -> Result<Detail, Error> {
        Ok(match payload {
            Payload::Create(create) => Detail::Created(self.initial(operation, create)?),
            Payload::Conflict(conflict) => Detail::Conflict(ConflictTarget {
                task: Label::of(entity, &self.tasks),
                part: conflict.part.clone(),
            }),
            _ => Detail::Sets(
                payload
                    .assignment()
                    .map(|assignment| self.set(operation, assignment))
                    .into_iter()
                    .collect(),
            ),
        })
    }

    fn initial(&self, operation: OpId, create: &Create) -> Result<Vec<Set>, Error> {
        let placement = self.placement()?;
        let fields = create
            .fields
            .iter()
            .map(|(name, value)| self.field(operation, name.clone(), value.clone()));
        let body = (!create.body.is_empty()).then(|| Set::Body(create.body.clone()));
        Ok(std::iter::once(placement)
            .chain(fields)
            .chain(body)
            .collect())
    }

    fn set(&self, operation: OpId, assignment: Assignment) -> Set {
        match assignment {
            Assignment::Field { field, value } => self.field(operation, field, value),
            Assignment::UnsetField(field) => Set::UnsetField(field),
            Assignment::Body(body) => Set::Body(body),
            Assignment::Relation { relation, present } => Set::Relation {
                peer: Label::of(relation.peer, &self.tasks),
                relation: relation.relation,
                present,
            },
        }
    }

    fn placement(&self) -> Result<Set, Error> {
        let placement = self.placement;
        Ok(Set::Placement {
            project: self.state.project_label(placement.project)?,
            kind: placement.kind.as_str().to_owned(),
            parent: placement.parent.map(|id| Label::of(id, &self.tasks)),
        })
    }

    fn field(&self, operation: OpId, name: FieldName, value: Value) -> Set {
        let value = match self.history.identity_value(operation, &name) {
            Some(id) => FieldValue::Identity(Label::of(id, &self.identities)),
            None => FieldValue::Value(value),
        };
        Set::Field { name, value }
    }
}
