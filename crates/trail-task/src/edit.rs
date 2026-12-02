use std::collections::BTreeMap;

use trail_id::EntityId;
use trail_jcs::Value;
use trail_payload::FieldName;
use trail_vocab::{TaskPriority, TaskResolution, TaskStatus, Vocabulary};

use crate::{Body, Error, Title, field};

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
        vocabulary: &Vocabulary,
        fields: &BTreeMap<FieldName, Value>,
    ) -> Result<Patch, Error> {
        let mut patch = Patch::default();
        let (changes, resolution) = match self {
            Self::Update(changes) => (changes, None),
            Self::Pickup(author) => (
                Changes {
                    status: Some(vocabulary.in_progress_status()),
                    assignee: Some(Some(author)),
                    ..Changes::default()
                },
                None,
            ),
            Self::Complete(resolution) => (
                Changes {
                    status: Some(vocabulary.closed_status()),
                    ..Changes::default()
                },
                Some(resolution),
            ),
            Self::Reopen => (
                Changes {
                    status: Some(vocabulary.in_progress_status()),
                    ..Changes::default()
                },
                None,
            ),
        };
        if let Some(status) = changes.status {
            let current = fields.get(&field("resolution"));
            if vocabulary.is_closed(Some(status.as_str())) {
                if let Some(resolution) = resolution {
                    patch.set_text("resolution", resolution.as_str());
                }
            } else if current.is_some() {
                patch.fields.push((field("resolution"), Value::Null));
            }
            patch.set_text("status", status.as_str());
        }
        if let Some(title) = changes.title {
            patch.set_text("title", title.as_str());
        }
        if let Some(priority) = changes.priority {
            patch.set_text("priority", priority.as_str());
        }
        if let Some(assignee) = changes.assignee {
            let value = assignee.map_or(Value::Null, |id| Value::String(id.to_string()));
            patch.fields.push((field("assignee"), value));
        }
        patch.body = changes.body.map(|body| body.0);
        check_resolution_change(
            vocabulary,
            |key| fields.get(&field(key)),
            patch.fields.iter().map(|(field, value)| (field, value)),
        )?;
        Ok(patch)
    }
}

pub fn check_resolution_change<'a>(
    vocabulary: &Vocabulary,
    current: impl Fn(&str) -> Option<&'a Value>,
    changes: impl IntoIterator<Item = (&'a FieldName, &'a Value)>,
) -> Result<(), Error> {
    let status = current("status").and_then(text);
    let resolution = current("resolution").and_then(text);
    let (mut next_status, mut next_resolution) = (status, resolution);
    let mut touches_resolution_rule = false;
    for (field, value) in changes {
        match field.as_str() {
            "status" => next_status = text(value),
            "resolution" => next_resolution = text(value),
            _ => continue,
        }
        touches_resolution_rule = true;
    }
    if touches_resolution_rule {
        check_resolution(vocabulary, next_status, next_resolution)
    } else {
        Ok(())
    }
}

fn check_resolution(
    vocabulary: &Vocabulary,
    status: Option<&str>,
    resolution: Option<&str>,
) -> Result<(), Error> {
    match (vocabulary.is_closed(status), resolution) {
        (true, Some(word)) if vocabulary.is_task_resolution(word) => Ok(()),
        (true, _) => Err(Error::ResolutionRequired),
        (false, Some(_)) => Err(Error::ResolutionOnOpenTask),
        (false, None) => Ok(()),
    }
}

fn text(value: &Value) -> Option<&str> {
    match value {
        Value::String(word) => Some(word),
        _ => None,
    }
}

impl Patch {
    fn set_text(&mut self, name: &str, value: &str) {
        self.fields.push((field(name), Value::String(value.into())));
    }
}
