//! One entity's log, read and checked by the schema, as typed values.

mod error;
mod identity;
mod project;
mod task;

use trail_id::EntityId;
use trail_jcs::Value;
use trail_op::{EntityType, OrderedRecords};
use trail_payload::FieldName;
use trail_schema::{CheckedLog, History, LogError, Schema, TypedLog};

pub use error::{Error, Unreadable};
pub use identity::Identity;
pub use project::Project;
pub use task::{Placement, Task};

/// Ties an entity kind to the checked fields its reader produces.
pub trait Entity: Sized {
    type Fields;
    const KIND: EntityType;

    fn read_log(
        schema: &Schema,
        entity: EntityId,
        records: OrderedRecords,
    ) -> Result<CheckedLog<Self::Fields>, LogError>;
    fn project(log: TypedLog<'_, Self::Fields>) -> Self;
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
    read(schema, entity, records)
}

pub fn project(
    schema: &Schema,
    entity: EntityId,
    records: OrderedRecords,
) -> Result<CheckedRead<Project>, Error> {
    read(schema, entity, records)
}

pub fn identity(
    schema: &Schema,
    entity: EntityId,
    records: OrderedRecords,
) -> Result<CheckedRead<Identity>, Error> {
    read(schema, entity, records)
}

fn read<T: Entity>(
    schema: &Schema,
    entity: EntityId,
    records: OrderedRecords,
) -> Result<CheckedRead<T>, Error> {
    let log =
        T::read_log(schema, entity, records).map_err(|source| Error::Log { entity, source })?;
    let entity = T::project(log.typed());
    Ok(Read { log, entity })
}

/// The identity that a value of the identity field `field` of `entity` names.
pub fn identity_reference(
    entity: EntityId,
    field: &FieldName,
    value: &Value,
) -> Result<EntityId, Error> {
    value
        .as_str()
        .and_then(|text| text.parse().ok())
        .ok_or_else(|| Error::Unreadable {
            entity,
            value: Unreadable::Field(field.clone()),
        })
}
