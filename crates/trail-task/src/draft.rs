use trail_id::EntityId;
use trail_one_line::Title;
use trail_payload::{Create, TaskLocation};
use trail_schema::{Schema, TaskKind, TaskPriority, UNASSIGNED, fields};

use crate::{Body, Error};

/// The task that a subtask goes under.
#[derive(Debug, Clone, Copy)]
pub struct Parent {
    pub id: EntityId,
    pub project: EntityId,
    pub is_subtask: bool,
}

#[derive(Debug, Clone)]
pub struct Draft {
    pub title: Title,
    pub kind: Option<TaskKind>,
    pub priority: Option<TaskPriority>,
    pub body: Option<Body>,
}

impl Draft {
    pub fn create(
        self,
        schema: &Schema,
        project: EntityId,
        parent: Option<Parent>,
        reporter: EntityId,
    ) -> Result<Create, Error> {
        let kind = match self.kind {
            None => schema.default_task_kind(parent.is_some()).clone(),
            Some(kind) => {
                match (schema.is_subtask(&kind), parent.is_some()) {
                    (true, false) => return Err(Error::ParentRequired),
                    (false, true) => return Err(Error::ParentForbidden),
                    _ => {}
                }
                kind
            }
        };
        if let Some(parent) = &parent {
            if parent.project != project {
                return Err(Error::ParentProject);
            }
            if parent.is_subtask {
                return Err(Error::ParentKind);
            }
        }
        let priority = self
            .priority
            .unwrap_or_else(|| schema.default_task_priority().clone());
        let stored_kind = if schema.is_subtask(&kind) {
            schema.default_task_kind(false)
        } else {
            &kind
        };
        let fields = [
            (fields::KIND, stored_kind.as_str().to_owned()),
            (fields::TITLE, self.title.as_str().to_owned()),
            (fields::STATUS, schema.initial_status().as_str().to_owned()),
            (fields::PRIORITY, priority.as_str().to_owned()),
            (fields::REPORTER, reporter.to_string()),
            (fields::ASSIGNEE, UNASSIGNED.to_string()),
        ]
        .map(|(field, text)| (field, trail_jcs::Value::String(text)))
        .into();
        Ok(Create {
            fields,
            body: self.body.map_or_else(String::new, |body| body.0),
            location: Some(TaskLocation::Parent(
                parent.map_or(project, |parent| parent.id),
            )),
        })
    }
}
