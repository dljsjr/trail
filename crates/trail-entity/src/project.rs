use trail_id::EntityId;
use trail_keys::ProjectKey;
use trail_one_line::OneLine;
use trail_op::{EntityType, OrderedRecords, Timestamp};
use trail_schema::{CheckedLog, LogError, ProjectStatus, Schema, TypedLog, fields::ProjectFields};

use crate::Entity;

#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    pub id: EntityId,
    pub key: ProjectKey,
    pub name: OneLine,
    pub description: Option<OneLine>,
    pub when_to_read: Option<OneLine>,
    pub status: Option<ProjectStatus>,
    pub body: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Entity for Project {
    type Fields = ProjectFields;
    const KIND: EntityType = EntityType::Project;

    fn read_log(
        schema: &Schema,
        entity: EntityId,
        records: OrderedRecords,
    ) -> Result<CheckedLog<ProjectFields>, LogError> {
        schema.read_project_log(entity, records)
    }

    fn project(log: TypedLog<'_, ProjectFields>) -> Self {
        Self::from_log(log)
    }
}

impl Project {
    pub fn from_log(checked: TypedLog<'_, ProjectFields>) -> Self {
        let fields = checked.fields();
        let log = checked.log();
        Self {
            id: log.entity(),
            key: fields.key.clone(),
            name: fields.name.clone(),
            description: fields.description.clone(),
            when_to_read: fields.when_to_read.clone(),
            status: fields.status.clone(),
            body: trail_projection::body(log),
            created_at: log.created_at(),
            updated_at: log.updated_at(),
        }
    }
}
