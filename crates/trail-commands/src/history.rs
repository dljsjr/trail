use std::collections::BTreeMap;

use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_keys::TaskRef;
use trail_log::Entry;
use trail_op::{EntityType, Source, Timestamp};
use trail_payload::{
    Assignment, ConflictPart, Create, FieldName, Payload, Placement, RelationType,
};

use crate::{
    Error, IdentityConfig, Label, Session, TaskFiles,
    conflicts::field_value,
    state::{State, label},
};

/// One operation of a task's log.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub id: OpId,
    /// The payload kind as stored.
    pub op: String,
    /// The conflicts that the change closes (storage spec 12.7).
    pub resolves: Vec<OpId>,
    pub envelope: Envelope,
    pub detail: Detail,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    pub source: Source,
    pub author: Option<Label>,
    pub time: Timestamp,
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

#[derive(Debug, Clone, PartialEq)]
pub enum FieldValue {
    Identity(Label),
    Value(Value),
}

impl<C: IdentityConfig, R: TaskFiles> Session<C, R> {
    /// The changes of a task in log order (storage spec 7.1).
    pub fn task_history(&mut self, task: &TaskRef) -> Result<Vec<Change>, Error> {
        let (state, id) = self.read_task(task)?;
        let reader = Reader {
            tasks: state.task_keys(),
            identities: state.identity_labels(),
            state: &state,
        };
        state
            .tasks
            .get(&id)
            .ok_or(Error::Unlisted(id))?
            .log
            .entries()
            .iter()
            .map(|entry| reader.change(entry))
            .collect()
    }
}

/// Turns operations into changes that name things by their current labels.
struct Reader<'a> {
    state: &'a State,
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
                    .map(|id| label(id, &self.identities)),
                time: operation.ts,
            },
            detail: self.detail(record.entity(), entry.payload())?,
        })
    }

    fn detail(&self, entity: EntityId, payload: &Payload) -> Result<Detail, Error> {
        Ok(match payload {
            Payload::Create(create) => Detail::Created(self.initial(entity, create)?),
            Payload::Conflict(conflict) => Detail::Conflict(ConflictTarget {
                task: label(entity, &self.tasks),
                part: conflict.part.clone(),
            }),
            _ => Detail::Sets(
                payload
                    .assignment()
                    .map(|assignment| self.set(entity, assignment))
                    .transpose()?
                    .into_iter()
                    .collect(),
            ),
        })
    }

    fn initial(&self, entity: EntityId, create: &Create) -> Result<Vec<Set>, Error> {
        let placement = create
            .placement
            .as_ref()
            .map(|placement| self.placement(placement));
        let fields = create
            .fields
            .iter()
            .map(|(name, value)| self.field(entity, name.clone(), value.clone()));
        let body = (!create.body.is_empty()).then(|| Set::Body(create.body.clone()));
        placement
            .into_iter()
            .map(Ok)
            .chain(fields)
            .chain(body.map(Ok))
            .collect()
    }

    fn set(&self, entity: EntityId, assignment: Assignment) -> Result<Set, Error> {
        Ok(match assignment {
            Assignment::Field { field, value } => self.field(entity, field, value)?,
            Assignment::UnsetField(field) => Set::UnsetField(field),
            Assignment::Body(body) => Set::Body(body),
            Assignment::Relation { relation, present } => Set::Relation {
                peer: label(relation.peer, &self.tasks),
                relation: relation.relation,
                present,
            },
        })
    }

    fn placement(&self, placement: &Placement) -> Set {
        Set::Placement {
            project: self.state.project_label(placement.project),
            kind: placement.kind.clone(),
            parent: placement.parent.map(|id| label(id, &self.tasks)),
        }
    }

    fn field(&self, entity: EntityId, name: FieldName, value: Value) -> Result<Set, Error> {
        let value = field_value(entity, EntityType::Task, &name, value, &self.identities)?;
        Ok(Set::Field { name, value })
    }
}
