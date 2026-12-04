use std::collections::BTreeMap;

use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_keys::TaskRef;
use trail_log::Entry;
use trail_op::{Source, Timestamp};
use trail_payload::{
    Assignment, ConflictPart, Create, FieldName, Payload, Placement, RelationType,
};

use crate::{
    Error, IdentityConfig, Label, Session, TaskFiles,
    state::{State, identity_reference, task_label},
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
    /// A `null` value means that the task no longer has the field.
    Field {
        name: FieldName,
        value: FieldValue,
    },
    Body(String),
    Relation {
        relation: RelationType,
        peer: Label,
        held: bool,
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
            schema: self.schema(),
        };
        Ok(state.tasks[&id]
            .log
            .entries()
            .iter()
            .map(|entry| reader.change(entry))
            .collect())
    }
}

/// Turns operations into changes that name things by their current labels.
struct Reader<'a> {
    state: &'a State,
    schema: &'a trail_schema::Schema,
    tasks: BTreeMap<EntityId, String>,
    identities: BTreeMap<EntityId, String>,
}

impl Reader<'_> {
    fn change(&self, entry: &Entry) -> Change {
        let record = entry.record();
        let operation = record.operation();
        Change {
            id: record.id(),
            op: operation.kind().as_str().to_owned(),
            resolves: record.resolves().to_vec(),
            envelope: Envelope {
                source: operation.origin().source(),
                author: operation.origin().author().map(|id| self.identity(id)),
                time: operation.ts,
            },
            detail: self.detail(record.entity(), entry.payload()),
        }
    }

    fn detail(&self, entity: EntityId, payload: &Payload) -> Detail {
        match payload {
            Payload::Create(create) => Detail::Created(self.initial(create)),
            Payload::Conflict(conflict) => Detail::Conflict(ConflictTarget {
                task: task_label(entity, &self.tasks),
                part: conflict.part.clone(),
            }),
            _ => Detail::Sets(
                payload
                    .assignment()
                    .map(|assignment| self.set(assignment))
                    .into_iter()
                    .collect(),
            ),
        }
    }

    fn initial(&self, create: &Create) -> Vec<Set> {
        let placement = create
            .placement
            .as_ref()
            .map(|placement| self.placement(placement));
        let fields = create
            .fields
            .iter()
            .map(|(name, value)| self.field(name, value));
        let body = (!create.body.is_empty()).then(|| Set::Body(create.body.clone()));
        placement.into_iter().chain(fields).chain(body).collect()
    }

    fn set(&self, assignment: Assignment) -> Set {
        match assignment {
            Assignment::Field { field, value } => self.field(&field, &value),
            Assignment::Body(body) => Set::Body(body),
            Assignment::Relation { relation, held } => Set::Relation {
                peer: task_label(relation.peer, &self.tasks),
                relation: relation.relation,
                held,
            },
        }
    }

    fn placement(&self, placement: &Placement) -> Set {
        Set::Placement {
            project: self.state.project_label(placement.project),
            kind: placement.kind.clone(),
            parent: placement.parent.map(|id| task_label(id, &self.tasks)),
        }
    }

    fn field(&self, name: &FieldName, value: &Value) -> Set {
        let identity = if self.schema.task_identity_fields().contains(&name.as_str()) {
            identity_reference(value, &self.identities)
        } else {
            None
        };
        let value = identity.map_or_else(|| FieldValue::Value(value.clone()), FieldValue::Identity);
        Set::Field {
            name: name.clone(),
            value,
        }
    }

    fn identity(&self, id: EntityId) -> Label {
        Label {
            id,
            name: self.identities.get(&id).cloned(),
        }
    }
}
