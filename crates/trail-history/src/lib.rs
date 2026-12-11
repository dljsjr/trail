//! A task's changes as shown.

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

use trail_citation::TextForm;

use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_keys::TaskRef;
use trail_log::Entry;
use trail_op::{EntityType, ImportProvenance, Source, Timestamp};
use trail_payload::{
    Assignment, ConflictPart, Create, FieldName, Payload, RelationType, TaskLocation,
};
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
    Project(Label),
    Parent(Label),
}

/// Reads the selected history and names its references at the same tip.
pub fn history(
    board: &PinnedBoard<'_>,
    reference: &TaskRef,
    schema: &Schema,
) -> Result<Vec<Change>, Error> {
    let task = board.history_task(reference)?;
    let entries = task.log.log().entries();
    let mut task_ids = BTreeSet::from([task.entity.id]);
    let mut project_ids = BTreeSet::new();
    let mut task_parents = BTreeSet::new();
    for entry in entries {
        let parent = match entry.payload() {
            Payload::AddRelation(relation) | Payload::RemoveRelation(relation) => {
                task_ids.insert(relation.peer);
                continue;
            }
            Payload::Create(create) => match &create.location {
                Some(TaskLocation::Legacy(placement)) => {
                    project_ids.insert(placement.project);
                    task_ids.extend(placement.parent);
                    continue;
                }
                Some(TaskLocation::Parent(parent)) => *parent,
                None => continue,
            },
            Payload::Move(parent) => *parent,
            _ => continue,
        };
        match board.parent_type(parent) {
            Some(EntityType::Project) => {
                project_ids.insert(parent);
            }
            Some(EntityType::Task) => {
                task_ids.insert(parent);
                task_parents.insert(parent);
            }
            _ => {}
        }
    }
    let projects = project_ids
        .into_iter()
        .map(|id| Ok((id, board.project_label(id)?)))
        .collect::<Result<_, Error>>()?;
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
        projects,
        tasks,
        task_parents,
        schema,
        identities: people
            .into_iter()
            .filter_map(|id| names.label(id).map(|label| (id, label)))
            .collect(),
        history: &task.log,
    };
    entries
        .iter()
        .map(|entry| {
            let mut change = reader.change(entry);
            show_citations(board, &mut change.detail)?;
            Ok(change)
        })
        .collect()
}

fn show_citations(board: &PinnedBoard<'_>, detail: &mut Detail) -> Result<(), Error> {
    let sets = match detail {
        Detail::Created(sets) | Detail::Sets(sets) => sets,
        Detail::Conflict(_) => return Ok(()),
    };
    for set in sets {
        let (form, text) = match set {
            Set::Body(body) => (TextForm::Block, body),
            Set::Field {
                name,
                value: FieldValue::Value(Value::String(title)),
            } if *name == fields::TITLE => (TextForm::Inline, title),
            _ => continue,
        };
        if let Cow::Owned(shown) = board.show_citations(form, text)? {
            *text = shown;
        }
    }
    Ok(())
}

/// Turns operations into changes that name things by their current labels.
struct Reader<'a> {
    projects: BTreeMap<EntityId, Label>,
    task_parents: BTreeSet<EntityId>,
    schema: &'a Schema,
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
        let mut initial = Vec::new();
        match &create.location {
            Some(TaskLocation::Legacy(placement)) => {
                initial.push(Set::Placement {
                    project: self
                        .projects
                        .get(&placement.project)
                        .cloned()
                        .unwrap_or(Label {
                            id: placement.project,
                            name: None,
                        }),
                    kind: placement.kind.clone(),
                    parent: placement.parent.map(|id| Label::of(id, &self.tasks)),
                });
            }
            Some(TaskLocation::Parent(parent)) => {
                let kind = create
                    .fields
                    .get(&fields::KIND)
                    .and_then(Value::as_str)
                    .and_then(|word| self.schema.stored_task_kind(word))
                    .map(|stored| {
                        self.schema
                            .shown_task_kind(stored, self.task_parents.contains(parent))
                            .as_str()
                    });
                match (self.parent(*parent), kind) {
                    (Set::Project(project), Some(kind)) => initial.push(Set::Placement {
                        project,
                        kind: kind.to_owned(),
                        parent: None,
                    }),
                    (location, kind) => {
                        initial.extend(kind.map(|kind| {
                            self.field(operation, fields::KIND, Value::String(kind.to_owned()))
                        }));
                        initial.push(location);
                    }
                }
            }
            None => {}
        }
        initial.extend(
            create
                .fields
                .iter()
                .filter(|(name, _)| *name != &fields::KIND)
                .map(|(name, value)| self.field(operation, name.clone(), value.clone())),
        );
        if !create.body.is_empty() {
            initial.push(Set::Body(create.body.clone()));
        }
        initial
    }

    fn set(&self, operation: OpId, assignment: Assignment) -> Set {
        match assignment {
            Assignment::Field { field, value } => self.field(operation, field, value),
            Assignment::UnsetField(field) => Set::UnsetField(field),
            Assignment::Body(body) => Set::Body(body),
            Assignment::Parent(parent) => self.parent(parent),
            Assignment::Relation { relation, present } => Set::Relation {
                peer: Label::of(relation.peer, &self.tasks),
                relation: relation.relation,
                present,
            },
        }
    }

    fn parent(&self, parent: EntityId) -> Set {
        match self.projects.get(&parent) {
            Some(project) => Set::Project(project.clone()),
            None => Set::Parent(Label::of(parent, &self.tasks)),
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
