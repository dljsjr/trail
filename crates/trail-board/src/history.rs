use std::collections::BTreeMap;

use trail_backend::Backend;
use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_keys::TaskRef;
use trail_log::Entry;
use trail_op::Source;
use trail_payload::{FieldName, Payload, Placement};

use crate::{
    Board, BoardRenderer, Error, IdentityConfig, Label,
    state::{State, identity_reference, task_label},
    task::resolve_task,
};

/// One operation of a task's log.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub id: OpId,
    /// The payload kind as stored.
    pub op: String,
    pub content: Content,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Understood { envelope: Envelope, detail: Detail },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    pub source: Source,
    pub author: Option<Label>,
    pub time: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Detail {
    /// The parts that the change sets. A `create` sets every part.
    Sets(Vec<Set>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Set {
    /// A `null` value means that the task no longer has the field.
    Field {
        name: FieldName,
        value: FieldValue,
    },
    Body(String),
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

impl<B: Backend, C: IdentityConfig, R: BoardRenderer> Board<B, C, R> {
    /// The changes of a task in log order (storage spec 7.1).
    pub fn task_history(&mut self, task: &TaskRef) -> Result<Vec<Change>, Error> {
        let state = self.read()?;
        let id = resolve_task(&state, task)?;
        let reader = Reader {
            tasks: state.task_keys(),
            identities: state.identity_labels(),
            state: &state,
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
    tasks: BTreeMap<EntityId, String>,
    identities: BTreeMap<EntityId, String>,
}

impl Reader<'_> {
    fn change(&self, entry: &Entry) -> Change {
        let (operation, payload) = entry.understood().expect("understood");
        Change {
            id: entry.record().id(),
            op: operation.kind.as_str().to_owned(),
            content: Content::Understood {
                envelope: Envelope {
                    source: operation.source.clone(),
                    author: operation.author.map(|id| self.identity(id)),
                    time: operation.ts,
                },
                detail: self.detail(payload),
            },
        }
    }

    fn detail(&self, payload: &Payload) -> Detail {
        Detail::Sets(match payload {
            Payload::Create(create) => {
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
            Payload::SetField { field, value } => vec![self.field(field, value)],
            _ => unimplemented!(),
        })
    }

    fn placement(&self, placement: &Placement) -> Set {
        Set::Placement {
            project: self.state.project_label(placement.project),
            kind: placement.kind.clone(),
            parent: placement.parent.map(|id| task_label(id, &self.tasks)),
        }
    }

    fn field(&self, name: &FieldName, value: &Value) -> Set {
        let value = identity_reference(name, value, &self.identities)
            .map_or_else(|| FieldValue::Value(value.clone()), FieldValue::Identity);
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
