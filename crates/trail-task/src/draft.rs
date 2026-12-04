use trail_id::EntityId;
use trail_one_line::Title;
use trail_payload::{Create, Placement};
use trail_schema::{Schema, TaskKind, TaskPriority, UNASSIGNED, fields};

use crate::{Body, Error};

#[derive(Debug)]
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
        parent: Option<(EntityId, &Placement)>,
        reporter: EntityId,
    ) -> Result<Create, Error> {
        let kind = self
            .kind
            .unwrap_or_else(|| schema.default_task_kind(parent.is_some()).clone());
        match (schema.is_subtask(&kind), parent.is_some()) {
            (true, false) => return Err(Error::ParentRequired),
            (false, true) => return Err(Error::ParentForbidden),
            _ => {}
        }
        if let Some((_, placement)) = parent {
            if placement.project != project {
                return Err(Error::ParentProject);
            }
            if !schema
                .stored_task_kind(&placement.kind)
                .is_some_and(|kind| !schema.is_subtask(kind))
            {
                return Err(Error::ParentKind);
            }
        }
        let priority = self
            .priority
            .unwrap_or_else(|| schema.default_task_priority().clone());
        let fields = [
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
            placement: Some(Placement {
                kind: kind.as_str().to_owned(),
                parent: parent.map(|(id, _)| id),
                project,
            }),
        })
    }
}
