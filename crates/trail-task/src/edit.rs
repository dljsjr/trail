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
                } else if !matches!(current, Some(Value::String(word)) if vocabulary.is_task_resolution(word))
                {
                    return Err(Error::ResolutionRequired);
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
        Ok(patch)
    }
}

impl Patch {
    fn set_text(&mut self, name: &str, value: &str) {
        self.fields.push((field(name), Value::String(value.into())));
    }
}
