use trail_id::EntityId;
use trail_jcs::Value;
use trail_log::Log;
use trail_op::Timestamp;
use trail_payload::FieldName;
use trail_projection::Projection;
use trail_schema::fields;

use crate::{Error, Unreadable};

/// The projection of a checked log, read value by value.
pub(crate) struct Values {
    pub projection: Projection,
}

impl Values {
    pub fn from_log(log: &Log) -> Self {
        Self {
            projection: trail_projection::project(log),
        }
    }

    pub fn optional<T>(
        &self,
        field: &FieldName,
        read: impl FnOnce(&Value) -> Option<T>,
    ) -> Result<Option<T>, Error> {
        self.projection
            .fields
            .get(field)
            .map(|value| {
                read(value).ok_or_else(|| self.unreadable(Unreadable::Field(field.clone())))
            })
            .transpose()
    }

    pub fn required<T>(
        &self,
        field: &FieldName,
        read: impl FnOnce(&Value) -> Option<T>,
    ) -> Result<T, Error> {
        self.optional(field, read)?
            .ok_or_else(|| self.unreadable(Unreadable::Field(field.clone())))
    }

    pub fn times(&self) -> Result<(Timestamp, Timestamp), Error> {
        self.projection
            .created_at
            .zip(self.projection.updated_at)
            .ok_or_else(|| self.unreadable(Unreadable::Times))
    }

    pub fn unreadable(&self, value: Unreadable) -> Error {
        Error::Unreadable {
            entity: self.entity(),
            value,
        }
    }

    pub fn entity(&self) -> EntityId {
        self.projection.entity
    }
}

pub(crate) fn strings(value: &Value) -> Option<Vec<String>> {
    Some(
        fields::stored_strings(value)?
            .into_iter()
            .map(str::to_owned)
            .collect(),
    )
}

pub(crate) fn parsed<T: std::str::FromStr>(value: &Value) -> Option<T> {
    value.as_str()?.parse().ok()
}
