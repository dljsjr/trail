//! One entity's log, read and checked by the schema, as typed values.

mod error;
mod identity;
mod project;
mod task;
mod values;

use trail_id::EntityId;
use trail_jcs::Value;
use trail_log::Log;
use trail_op::{EntityType, Record};
use trail_payload::FieldName;
use trail_schema::{CheckedLog, Schema};

use values::Values;

pub use error::{Error, Unreadable};
pub use identity::Identity;
pub use project::Project;
pub use task::{Placement, Task};

/// An entity's log and what it currently holds.
#[derive(Debug)]
pub struct Read<T, L = Log> {
    pub log: L,
    pub entity: T,
}

pub fn task(
    schema: &Schema,
    entity: EntityId,
    records: impl IntoIterator<Item = Record>,
) -> Result<Read<Task, CheckedLog>, Error> {
    read(schema, EntityType::Task, entity, records, |log| {
        Task::from_log(schema, log)
    })
}

pub fn project(
    schema: &Schema,
    entity: EntityId,
    records: impl IntoIterator<Item = Record>,
) -> Result<Read<Project, CheckedLog>, Error> {
    read(schema, EntityType::Project, entity, records, |log| {
        project::build(schema, Values::from_log(log))
    })
}

pub fn identity(
    schema: &Schema,
    entity: EntityId,
    records: impl IntoIterator<Item = Record>,
) -> Result<Read<Identity, CheckedLog>, Error> {
    read(schema, EntityType::Identity, entity, records, |log| {
        identity::build(Values::from_log(log))
    })
}

fn read<T>(
    schema: &Schema,
    ty: EntityType,
    entity: EntityId,
    records: impl IntoIterator<Item = Record>,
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
