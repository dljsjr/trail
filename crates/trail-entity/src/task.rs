use std::collections::{BTreeMap, BTreeSet};

use trail_id::EntityId;
use trail_log::{Log, ObservedConflict};
use trail_one_line::Title;
use trail_op::Timestamp;
use trail_payload::{Relation, RelationType};
use trail_projection::Projection;
use trail_schema::{Schema, TaskKind, TaskPriority, TaskResolution, TaskStatus, fields};

use crate::{
    Error, Unreadable,
    values::{Values, parsed, strings},
};

#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub id: EntityId,
    pub placement: Placement,
    pub title: Title,
    pub status: TaskStatus,
    pub priority: TaskPriority,
    pub resolution: Option<TaskResolution>,
    pub assignee: EntityId,
    pub reporter: EntityId,
    pub legacy_keys: Option<Vec<String>>,
    pub body: String,
    pub relations: BTreeMap<RelationType, BTreeSet<EntityId>>,
    pub conflicts: Vec<ObservedConflict>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub project: EntityId,
    pub kind: TaskKind,
    pub parent: Option<EntityId>,
}

impl Task {
    /// Projects a task log that has passed the schema checks.
    pub fn from_log(schema: &Schema, log: &Log) -> Result<Self, Error> {
        Self::from_projection(schema, trail_projection::project(log))
    }

    /// Interprets projected values using the same schema as a log read.
    pub fn from_projection(schema: &Schema, projection: Projection) -> Result<Self, Error> {
        build(schema, Values { projection })
    }
}

fn build(schema: &Schema, values: Values) -> Result<Task, Error> {
    let placement = values
        .projection
        .placement
        .as_ref()
        .and_then(|placement| {
            Some(Placement {
                project: placement.project,
                kind: schema.stored_task_kind(&placement.kind)?.clone(),
                parent: placement.parent,
            })
        })
        .ok_or_else(|| values.unreadable(Unreadable::Placement))?;
    let (created_at, updated_at) = values.times()?;
    Ok(Task {
        id: values.entity(),
        placement,
        title: values.required(&fields::TITLE, parsed::<Title>)?,
        status: values.required(&fields::STATUS, |value| {
            schema.stored_task_status(value.as_str()?).cloned()
        })?,
        priority: values.required(&fields::PRIORITY, |value| {
            schema.stored_task_priority(value.as_str()?).cloned()
        })?,
        resolution: values.optional(&fields::RESOLUTION, |value| {
            schema.stored_task_resolution(value.as_str()?).cloned()
        })?,
        assignee: values.required(&fields::ASSIGNEE, parsed::<EntityId>)?,
        reporter: values.required(&fields::REPORTER, |value| {
            parsed(value).filter(|&identity| fields::can_report_task(identity))
        })?,
        legacy_keys: values.optional(&fields::LEGACY_KEYS, strings)?,
        relations: by_type(values.projection.relations),
        conflicts: values.projection.open_conflicts,
        body: values.projection.body,
        created_at,
        updated_at,
    })
}

fn by_type(relations: BTreeSet<Relation>) -> BTreeMap<RelationType, BTreeSet<EntityId>> {
    let mut peers = BTreeMap::new();
    for link in relations {
        peers
            .entry(link.relation)
            .or_insert_with(BTreeSet::new)
            .insert(link.peer);
    }
    peers
}

#[cfg(test)]
mod tests {
    use trail_jcs::Value;
    use trail_op::EntityType;
    use trail_payload::{FieldName, Placement as Stored};
    use trail_projection::Projection;
    use trail_recovery::{Recover, Recovery};
    use trail_schema::UNASSIGNED;

    use super::*;

    fn id(seed: u8) -> EntityId {
        EntityId::from_bytes([seed; 32])
    }

    /// A projection that no history gives unless the schema accepts it.
    fn projection() -> Projection {
        let fields = [
            (fields::TITLE, "Title".to_owned()),
            (fields::STATUS, "NOT STARTED".to_owned()),
            (fields::PRIORITY, "LOW".to_owned()),
            (fields::ASSIGNEE, UNASSIGNED.to_string()),
            (fields::REPORTER, id(2).to_string()),
        ];
        Projection {
            entity: id(1),
            entity_type: EntityType::Task,
            fields: fields
                .map(|(field, text)| (field, Value::String(text)))
                .into(),
            body: String::new(),
            relations: Default::default(),
            placement: Some(Stored {
                kind: "TASK".into(),
                parent: None,
                project: id(3),
            }),
            open_conflicts: Vec::new(),
            created_at: Some(Timestamp::EPOCH),
            updated_at: Some(Timestamp::EPOCH),
        }
    }

    fn refusal(projection: Projection) -> Unreadable {
        let error = build(&Schema::format_1(), Values { projection }).unwrap_err();
        assert_eq!(error.recovery(), Some(Recovery::Bug), "{error}");
        match error {
            Error::Unreadable { entity, value } => {
                assert_eq!(entity, id(1));
                value
            }
            other => panic!("expected an unreadable value, not {other}"),
        }
    }

    #[test]
    fn the_projection_that_the_refusals_start_from_is_read() {
        build(
            &Schema::format_1(),
            Values {
                projection: projection(),
            },
        )
        .unwrap();
    }

    #[test]
    fn a_value_that_the_schema_would_refuse_is_a_bug_and_gets_no_default() {
        let text = |text: &str| Value::String(text.into());
        let refused: [(FieldName, Value); 8] = [
            (fields::TITLE, text("")),
            (fields::STATUS, text("done")),
            (fields::PRIORITY, Value::Bool(true)),
            (fields::RESOLUTION, text("LATER")),
            (fields::ASSIGNEE, text("someone")),
            (fields::REPORTER, text("someone")),
            (fields::REPORTER, text(&UNASSIGNED.to_string())),
            (fields::LEGACY_KEYS, Value::Bool(true)),
        ];
        for (field, value) in refused {
            let mut projection = projection();
            projection.fields.insert(field.clone(), value);

            assert_eq!(refusal(projection), Unreadable::Field(field));
        }
    }

    #[test]
    fn a_missing_required_value_is_a_bug() {
        let mut missing = projection();
        missing.fields.remove(&fields::STATUS);
        assert_eq!(refusal(missing), Unreadable::Field(fields::STATUS));

        let mut unplaced = projection();
        unplaced.placement = None;
        assert_eq!(refusal(unplaced), Unreadable::Placement);

        let mut unknown_kind = projection();
        unknown_kind.placement = Some(Stored {
            kind: "EPIC".into(),
            parent: None,
            project: id(3),
        });
        assert_eq!(refusal(unknown_kind), Unreadable::Placement);

        let mut untimed = projection();
        untimed.updated_at = None;
        assert_eq!(refusal(untimed), Unreadable::Times);
    }
}
