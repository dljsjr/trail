use trail_id::EntityId;
use trail_jcs::Value;
use trail_one_line::Title;
use trail_payload::{Assignment, FieldName};
use trail_schema::{Schema, TaskPriority, TaskResolution, TaskStatus, fields};

use crate::{Body, Error};

#[derive(Debug)]
pub struct Changes<A = EntityId> {
    pub title: Option<Title>,
    pub status: Option<TaskStatus>,
    pub priority: Option<TaskPriority>,
    pub assignee: Option<A>,
    pub body: Option<Body>,
}

impl<A> Default for Changes<A> {
    fn default() -> Self {
        Self {
            title: None,
            status: None,
            priority: None,
            assignee: None,
            body: None,
        }
    }
}

#[derive(Debug)]
pub enum Edit {
    Update(Changes),
    Pickup(EntityId),
    Complete(TaskResolution),
    Reopen,
}

impl Edit {
    /// The assignments that make the edit to a task that now has `status` and
    /// `resolution`.
    pub fn plan(
        self,
        schema: &Schema,
        status: &TaskStatus,
        resolution: Option<&TaskResolution>,
    ) -> Result<Vec<Assignment>, Error> {
        let mut patch = Vec::new();
        let (changes, requested) = match self {
            Self::Update(changes) => (changes, None),
            Self::Pickup(author) => (
                Changes {
                    status: Some(schema.pickup_status().clone()),
                    assignee: Some(author),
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
            if let Some(resolution) = requested {
                patch.push(set_text(fields::RESOLUTION, resolution.as_str()));
            }
            patch.push(set_text(fields::STATUS, status.as_str()));
        }
        if let Some(title) = changes.title {
            patch.push(set_text(fields::TITLE, title.as_str()));
        }
        if let Some(priority) = changes.priority {
            patch.push(set_text(fields::PRIORITY, priority.as_str()));
        }
        if let Some(assignee) = changes.assignee {
            patch.push(set_text(fields::ASSIGNEE, &assignee.to_string()));
        }
        if let Some(body) = changes.body {
            patch.push(Assignment::Body(body.0));
        }
        if let Some(clear) = plan_resolution_change(schema, status, resolution, &patch)? {
            patch.insert(0, clear);
        }
        Ok(patch)
    }
}

/// Checks the requested status and resolution against what the task has now,
/// and returns an implicit clear when a status change leaves the task open
/// without requesting a resolution.
pub fn plan_resolution_change(
    schema: &Schema,
    status: &TaskStatus,
    resolution: Option<&TaskResolution>,
    changes: &[Assignment],
) -> Result<Option<Assignment>, Error> {
    let (mut requested_status, mut requested_resolution) = (None, None);
    for change in changes {
        match change {
            Assignment::Field { field, value } if field == &fields::STATUS => {
                requested_status = Some(read_new(field, value, |word| {
                    schema.stored_task_status(word)
                })?);
            }
            Assignment::Field { field, value } if field == &fields::RESOLUTION => {
                requested_resolution = Some(Some(read_new(field, value, |word| {
                    schema.stored_task_resolution(word)
                })?));
            }
            Assignment::UnsetField(field) if field == &fields::RESOLUTION => {
                requested_resolution = Some(None)
            }
            _ => {}
        }
    }
    if requested_status.is_none() && requested_resolution.is_none() {
        return Ok(None);
    }
    let closed = schema.is_closed(requested_status.unwrap_or(status));
    let clear = requested_status.is_some()
        && !closed
        && requested_resolution.is_none()
        && resolution.is_some();
    let next_resolution = if clear {
        None
    } else {
        requested_resolution.unwrap_or(resolution)
    };
    check_resolution(closed, next_resolution)?;
    Ok(clear.then_some(Assignment::UnsetField(fields::RESOLUTION)))
}

fn read_new<'a, T>(
    field: &FieldName,
    value: &Value,
    read: impl FnOnce(&str) -> Option<&'a T>,
) -> Result<&'a T, Error> {
    value
        .as_str()
        .and_then(read)
        .ok_or_else(|| Error::UnreadableChange(field.clone()))
}

fn check_resolution(closed: bool, resolution: Option<&TaskResolution>) -> Result<(), Error> {
    match (closed, resolution) {
        (true, Some(_)) => Ok(()),
        (true, _) => Err(Error::ResolutionRequired),
        (false, Some(_)) => Err(Error::ResolutionOnOpenTask),
        (false, None) => Ok(()),
    }
}

fn set_text(field: FieldName, value: &str) -> Assignment {
    Assignment::Field {
        field,
        value: Value::String(value.into()),
    }
}
