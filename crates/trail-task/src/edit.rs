use std::collections::BTreeMap;

use trail_id::EntityId;
use trail_jcs::Value;
use trail_one_line::Title;
use trail_payload::FieldName;
use trail_schema::{Schema, TaskPriority, TaskResolution, TaskStatus, fields};

use crate::{Body, Error};

#[derive(Debug, Default)]
pub struct Changes {
    pub title: Option<Title>,
    pub status: Option<TaskStatus>,
    pub priority: Option<TaskPriority>,
    /// None leaves the assignee unchanged; Some(None) clears it.
    pub assignee: Option<Option<EntityId>>,
    pub body: Option<Body>,
}

#[derive(Debug)]
pub enum Edit {
    Update(Changes),
    Pickup(EntityId),
    Complete(TaskResolution),
    Reopen,
}

#[derive(Debug, Default, PartialEq)]
pub struct Patch {
    pub fields: Vec<(FieldName, Value)>,
    pub body: Option<String>,
}

impl Edit {
    pub fn plan(
        self,
        schema: &Schema,
        fields: &BTreeMap<FieldName, Value>,
    ) -> Result<Patch, Error> {
        let mut patch = Patch::default();
        let (changes, resolution) = match self {
            Self::Update(changes) => (changes, None),
            Self::Pickup(author) => (
                Changes {
                    status: Some(schema.pickup_status().clone()),
                    assignee: Some(Some(author)),
                    ..Changes::default()
                },
                None,
            ),
            Self::Complete(resolution) => (
                Changes {
                    status: Some(schema.closed_status().clone()),
                    ..Changes::default()
                },
                Some(resolution),
            ),
            Self::Reopen => (
                Changes {
                    status: Some(schema.pickup_status().clone()),
                    ..Changes::default()
                },
                None,
            ),
        };
        if let Some(status) = changes.status {
            if let Some(resolution) = resolution {
                patch.set_text(fields::RESOLUTION, resolution.as_str());
            }
            patch.set_text(fields::STATUS, status.as_str());
        }
        if let Some(title) = changes.title {
            patch.set_text(fields::TITLE, title.as_str());
        }
        if let Some(priority) = changes.priority {
            patch.set_text(fields::PRIORITY, priority.as_str());
        }
        if let Some(assignee) = changes.assignee {
            let value = assignee.map_or(Value::Null, |id| Value::String(id.to_string()));
            patch.fields.push((fields::ASSIGNEE, value));
        }
        patch.body = changes.body.map(|body| body.0);
        if let Some(clear) = plan_resolution_change(
            schema,
            |key| fields.get(key),
            patch.fields.iter().map(|(field, value)| (field, value)),
        )? {
            patch.fields.insert(0, clear);
        }
        Ok(patch)
    }
}

/// Checks the requested status and resolution, and returns an implicit clear
/// when a status change leaves the task open without requesting a resolution.
pub fn plan_resolution_change<'a>(
    schema: &Schema,
    current: impl Fn(&FieldName) -> Option<&'a Value>,
    changes: impl IntoIterator<Item = (&'a FieldName, &'a Value)>,
) -> Result<Option<(FieldName, Value)>, Error> {
    let (mut requested_status, mut requested_resolution) = (None, None);
    for (field, value) in changes {
        if field == &fields::STATUS {
            requested_status = Some(value);
        } else if field == &fields::RESOLUTION {
            requested_resolution = Some(value);
        }
    }
    if requested_status.is_none() && requested_resolution.is_none() {
        return Ok(None);
    }
    let status = requested_status
        .or_else(|| current(&fields::STATUS))
        .and_then(Value::as_str)
        .and_then(|word| schema.stored_task_status(word));
    let closed = status.is_some_and(|status| schema.is_closed(status));
    let resolution = current(&fields::RESOLUTION);
    let clear = requested_status.is_some()
        && !closed
        && requested_resolution.is_none()
        && resolution.is_some();
    let next_resolution = if clear {
        None
    } else {
        requested_resolution
            .or(resolution)
            .and_then(Value::as_str)
            .and_then(|word| schema.stored_task_resolution(word))
    };
    check_resolution(closed, next_resolution)?;
    Ok(clear.then_some((fields::RESOLUTION, Value::Null)))
}

fn check_resolution(closed: bool, resolution: Option<&TaskResolution>) -> Result<(), Error> {
    match (closed, resolution) {
        (true, Some(_)) => Ok(()),
        (true, _) => Err(Error::ResolutionRequired),
        (false, Some(_)) => Err(Error::ResolutionOnOpenTask),
        (false, None) => Ok(()),
    }
}

impl Patch {
    fn set_text(&mut self, name: FieldName, value: &str) {
        self.fields.push((name, Value::String(value.into())));
    }
}
