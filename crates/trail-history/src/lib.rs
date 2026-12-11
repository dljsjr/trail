//! A task's changes as shown.

use std::collections::{BTreeMap, BTreeSet};

use trail_entity::Placement;
use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_keys::TaskRef;
use trail_log::Entry;
use trail_op::{ImportProvenance, Source, Timestamp};
use trail_payload::{Assignment, ConflictPart, Create, FieldName, Payload, RelationType};
use trail_schema::{History, Schema, TaskData, fields};
use trail_views::{Error, FieldValue, Label, PinnedBoard};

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

/// Reads the selected history and names its references at the same tip.
pub fn history(
    board: &PinnedBoard<'_, '_>,
    schema: &Schema,
    reference: &TaskRef,
) -> Result<Vec<Change>, Error> {
    let task = board.history_task(schema, reference)?;
    let entries = task.log.log().entries();
    let placement = &task.entity.placement;
    let peers = entries.iter().filter_map(|entry| match entry.payload() {
        Payload::AddRelation(relation) | Payload::RemoveRelation(relation) => Some(relation.peer),
        _ => None,
    });
    let task_ids: BTreeSet<_> = std::iter::once(task.entity.id)
        .chain(placement.parent)
        .chain(peers)
        .collect();
    let mut tasks = BTreeMap::new();
    for id in task_ids {
        if let Some(key) = board.task_key(id)? {
            tasks.insert(id, key);
        }
    }
    let identities = board.identities()?;
    let names = identities.names();
    let people: BTreeSet<_> = entries
        .iter()
        .flat_map(|entry| {
            let record = entry.record();
            [
                record.operation().origin().author(),
                task.log.identity_value(record.id(), &fields::ASSIGNEE),
                task.log.identity_value(record.id(), &fields::REPORTER),
            ]
            .into_iter()
            .flatten()
        })
        .collect();
    let reader = Reader {
        project: board.project_label(placement.project)?,
        tasks,
        identities: people
            .into_iter()
            .filter_map(|id| names.label(id).map(|label| (id, label)))
            .collect(),
        placement,
        history: &task.log,
    };
    Ok(entries.iter().map(|entry| reader.change(entry)).collect())
}

/// Turns operations into changes that name things by their current labels.
struct Reader<'a> {
    project: Label,
    placement: &'a Placement,
    history: &'a History<TaskData>,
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
                author: operation
                    .origin()
                    .author()
                    .map(|id| Label::of(id, &self.identities)),
                time: operation.ts,
                provenance: operation.origin().provenance().cloned(),
            },
            detail: self.detail(record.id(), record.entity(), entry.payload()),
        }
    }

    fn detail(&self, operation: OpId, entity: EntityId, payload: &Payload) -> Detail {
        match payload {
            Payload::Create(create) => Detail::Created(self.initial(operation, create)),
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
        }
    }

    fn initial(&self, operation: OpId, create: &Create) -> Vec<Set> {
        let placement = self.placement();
        let fields = create
            .fields
            .iter()
            .map(|(name, value)| self.field(operation, name.clone(), value.clone()));
        let body = (!create.body.is_empty()).then(|| Set::Body(create.body.clone()));
        std::iter::once(placement)
            .chain(fields)
            .chain(body)
            .collect()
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

    fn placement(&self) -> Set {
        let placement = self.placement;
        Set::Placement {
            project: self.project.clone(),
            kind: placement.kind.as_str().to_owned(),
            parent: placement.parent.map(|id| Label::of(id, &self.tasks)),
        }
    }

    fn field(&self, operation: OpId, name: FieldName, value: Value) -> Set {
        let value = match self.history.identity_value(operation, &name) {
            Some(id) => FieldValue::Identity(Label::of(id, &self.identities)),
            None => FieldValue::Value(value),
        };
        Set::Field { name, value }
    }
}
