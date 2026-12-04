use trail_id::EntityId;
use trail_keys::ProjectKey;
use trail_log::ObservedConflict;
use trail_one_line::OneLine;
use trail_op::Timestamp;
use trail_schema::{ProjectStatus, Schema, fields};

use crate::{
    Error,
    values::{Values, parsed},
};

#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    pub id: EntityId,
    pub key: ProjectKey,
    pub name: OneLine,
    pub description: Option<OneLine>,
    pub when_to_read: Option<OneLine>,
    pub status: Option<ProjectStatus>,
    pub body: String,
    pub conflicts: Vec<ObservedConflict>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

pub(crate) fn build(schema: &Schema, values: Values) -> Result<Project, Error> {
    let (created_at, updated_at) = values.times()?;
    Ok(Project {
        id: values.entity(),
        key: values.required(&fields::KEY, parsed::<ProjectKey>)?,
        name: values.required(&fields::NAME, parsed::<OneLine>)?,
        description: values.optional(&fields::DESCRIPTION, parsed::<OneLine>)?,
        when_to_read: values.optional(&fields::WHEN_TO_READ, parsed::<OneLine>)?,
        status: values.optional(&fields::STATUS, |value| {
            schema.stored_project_status(value.as_str()?).cloned()
        })?,
        conflicts: values.projection.open_conflicts,
        body: values.projection.body,
        created_at,
        updated_at,
    })
}
