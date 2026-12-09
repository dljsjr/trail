//! One entity's log, read and checked by the schema, as typed values.

mod error;
mod identity;
mod project;
mod task;
mod values;

use trail_id::EntityId;
use trail_jcs::Value;
use trail_log::Log;
use trail_op::{EntityType, OrderedRecords};
use trail_payload::FieldName;
use trail_schema::{CheckedLog, History, Schema, TaskData};

use values::Values;

pub use error::{Error, Unreadable};
pub use identity::Identity;
pub use project::Project;
pub use task::{Placement, Task};

/// The typed field proof a reader keeps for this kind of entity.
pub trait Entity {
    type Fields;
}

impl Entity for Task {
    type Fields = TaskData;
}

impl Entity for Project {
    type Fields = ();
}

impl Entity for Identity {
    type Fields = ();
}

pub type CheckedRead<T> = Read<T, CheckedLog<<T as Entity>::Fields>>;

/// An entity's log and what it currently holds.
#[derive(Debug)]
pub struct Read<T: Entity, L = History<<T as Entity>::Fields>> {
    pub log: L,
    pub entity: T,
}

pub fn task(
    schema: &Schema,
    entity: EntityId,
    records: OrderedRecords,
) -> Result<CheckedRead<Task>, Error> {
    let log = schema
        .read_task_log(entity, records)
        .map_err(|source| Error::Log { entity, source })?;
    let entity = Task::from_log(log.typed());
    Ok(Read { log, entity })
}

pub fn project(
    schema: &Schema,
    entity: EntityId,
    records: OrderedRecords,
) -> Result<Read<Project, CheckedLog>, Error> {
    read(schema, EntityType::Project, entity, records, |log| {
        Project::from_log(schema, log)
    })
}

pub fn identity(
    schema: &Schema,
    entity: EntityId,
    records: OrderedRecords,
) -> Result<Read<Identity, CheckedLog>, Error> {
    read(schema, EntityType::Identity, entity, records, |log| {
        identity::build(Values::from_log(log))
    })
}

fn read<T: Entity<Fields = ()>>(
    schema: &Schema,
    ty: EntityType,
    entity: EntityId,
    records: OrderedRecords,
    build: impl FnOnce(&Log) -> Result<T, Error>,
) -> Result<Read<T, CheckedLog>, Error> {
    let log = schema
        .read_log(ty, entity, records)
        .map_err(|source| Error::Log { entity, source })?;
    let entity = build(log.log())?;
    Ok(Read { log, entity })
}

/// The identity that a value of the identity field `field` of `entity` names.
pub fn identity_reference(
    entity: EntityId,
    field: &FieldName,
    value: &Value,
) -> Result<EntityId, Error> {
    values::parsed(value).ok_or_else(|| Error::Unreadable {
        entity,
        value: Unreadable::Field(field.clone()),
    })
}
