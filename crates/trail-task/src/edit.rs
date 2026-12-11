use trail_id::EntityId;
use trail_jcs::Value;
use trail_one_line::Title;
use trail_payload::{Assignment, FieldName};
use trail_schema::{Schema, TaskPriority, TaskResolution, TaskStatus, fields};

use crate::{Body, Error};

#[derive(Debug, Clone)]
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
        let changes = match self {
            Self::Update(changes) => changes,
            Self::Pickup(author) => Changes {
                status: Some(schema.pickup_status().clone()),
                assignee: Some(author),
                ..Changes::default()
            },
            Self::Complete(resolution) => {
                return Ok(vec![
                    set_text(fields::RESOLUTION, resolution.as_str()),
                    set_text(fields::STATUS, schema.closed_status().as_str()),
                ]);
            }
            Self::Reopen => Changes {
                status: Some(schema.pickup_status().clone()),
                ..Changes::default()
            },
        };
        patch.extend(plan_resolution_change(
            schema,
            status,
            resolution,
            changes.status.as_ref(),
            ResolutionChange::Keep,
        )?);
        if let Some(status) = changes.status {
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
        Ok(patch)
    }
}

#[derive(Clone, Copy)]
pub enum ResolutionChange<'a> {
    Keep,
    Set(&'a TaskResolution),
    Clear,
}

/// Checks the status and resolution the task would have after the edit.
/// Opening a task clears its existing resolution unless the edit specifies one.
pub fn plan_resolution_change(
    schema: &Schema,
    status: &TaskStatus,
    resolution: Option<&TaskResolution>,
    requested_status: Option<&TaskStatus>,
    requested_resolution: ResolutionChange<'_>,
) -> Result<Option<Assignment>, Error> {
    if requested_status.is_none() && matches!(requested_resolution, ResolutionChange::Keep) {
        return Ok(None);
    }
    let closed = schema.is_closed(requested_status.unwrap_or(status));
    let clear = requested_status.is_some()
        && !closed
        && matches!(requested_resolution, ResolutionChange::Keep)
        && resolution.is_some();
    let next_resolution = match requested_resolution {
        ResolutionChange::Set(value) => Some(value),
        ResolutionChange::Clear => None,
        ResolutionChange::Keep if clear => None,
        ResolutionChange::Keep => resolution,
    };
    check_resolution(closed, next_resolution)?;
    Ok(clear.then_some(Assignment::UnsetField(fields::RESOLUTION)))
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
