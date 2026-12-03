use std::collections::BTreeMap;

use trail_backend::Backend;
use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_keys::TaskRef;
use trail_log::Entry;
use trail_op::{Form, Source};
use trail_payload::{
    Assignment, ConflictKind, Create, FieldName, Part, Payload, Placement, Relation, RelationType,
    Target,
};

use crate::{
    BoardRenderer, Error, IdentityConfig, Label, Session,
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
    pub content: Content,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Understood {
        envelope: Envelope,
        detail: Detail,
    },
    /// A newer version of Trail wrote the payload (storage spec 15.2).
    NewerPayload {
        envelope: Envelope,
    },
    /// A newer version of Trail wrote the envelope, so only the operation's
    /// kind and what it resolves can be read (storage spec 15.2).
    NewerEnvelope,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    pub source: Source,
    pub author: Option<Label>,
    pub time: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Detail {
    /// The initial values of the parts, as the `create` set them.
    Created(Vec<Set>),
    /// The parts that the change sets.
    Sets(Vec<Set>),
    /// A recorded conflict, which sets nothing.
    Conflict {
        kind: ConflictKind,
        targets: Vec<ConflictTarget>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictTarget {
    pub task: Label,
    pub part: TargetPart,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetPart {
    Field(FieldName),
    Body,
    Placement,
    Relation { relation: RelationType, peer: Label },
}

impl TargetPart {
    pub fn part(&self) -> Part {
        match self {
            Self::Field(name) => Part::Field(name.clone()),
            Self::Body => Part::Body,
            Self::Placement => Part::Placement,
            Self::Relation { relation, peer } => Part::Relation(Relation {
                relation: relation.clone(),
                peer: peer.id,
            }),
        }
    }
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

impl<B: Backend, C: IdentityConfig, R: BoardRenderer> Session<B, C, R> {
    /// The changes of a task in log order (storage spec 7.1).
    pub fn task_history(&mut self, task: &TaskRef) -> Result<Vec<Change>, Error> {
        let (state, id) = self.read_task(task)?;
        let reader = Reader {
            tasks: state.task_keys(),
            identities: state.identity_labels(),
            state: &state,
            vocabulary: self.vocabulary(),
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
    vocabulary: &'a trail_vocab::Vocabulary,
    tasks: BTreeMap<EntityId, String>,
    identities: BTreeMap<EntityId, String>,
}

impl Reader<'_> {
    fn change(&self, entry: &Entry) -> Change {
        let record = entry.record();
        let (op, content) = match record.form() {
            Form::NotUnderstood(foreign) => (foreign.op.clone(), Content::NewerEnvelope),
            Form::Understood(operation) => {
                let envelope = Envelope {
                    source: operation.source.clone(),
                    author: operation.author.map(|id| self.identity(id)),
                    time: operation.ts,
                };
                let content = match entry.understood() {
                    Some((_, payload)) => Content::Understood {
                        envelope,
                        detail: self.detail(payload),
                    },
                    None => Content::NewerPayload { envelope },
                };
                (operation.kind.as_str().to_owned(), content)
            }
        };
        Change {
            id: record.id(),
            op,
            resolves: record.resolves().to_vec(),
            content,
        }
    }

    fn detail(&self, payload: &Payload) -> Detail {
        match payload {
            Payload::Create(create) => Detail::Created(self.initial(create)),
            Payload::Conflict(conflict) => Detail::Conflict {
                kind: conflict.kind.clone(),
                targets: conflict
                    .targets
                    .iter()
                    .map(|target| self.target(target))
                    .collect(),
            },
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
            Assignment::Placement(placement) => self.placement(&placement),
        }
    }

    fn target(&self, target: &Target) -> ConflictTarget {
        let part = match &target.part {
            Part::Field(name) => TargetPart::Field(name.clone()),
            Part::Body => TargetPart::Body,
            Part::Placement => TargetPart::Placement,
            Part::Relation(relation) => TargetPart::Relation {
                relation: relation.relation.clone(),
                peer: task_label(relation.peer, &self.tasks),
            },
        };
        ConflictTarget {
            task: task_label(target.entity, &self.tasks),
            part,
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
        let identity = if self
            .vocabulary
            .task_identity_fields()
            .contains(&name.as_str())
        {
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
