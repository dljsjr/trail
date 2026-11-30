use trail_id::EntityId;
use trail_payload::{Create, Placement};
use trail_vocab::{TaskKind, TaskPriority, Vocabulary};

use crate::{Body, Error, Title};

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
        vocabulary: &Vocabulary,
        project: EntityId,
        parent: Option<(EntityId, &Placement)>,
        reporter: EntityId,
    ) -> Result<Create, Error> {
        let kind = self
            .kind
            .unwrap_or_else(|| vocabulary.default_task_kind(parent.is_some()));
        match (vocabulary.is_subtask(&kind), parent.is_some()) {
            (true, false) => return Err(Error::ParentRequired),
            (false, true) => return Err(Error::ParentForbidden),
            _ => {}
        }
        if let Some((_, placement)) = parent {
            if placement.project != project {
                return Err(Error::ParentProject);
            }
            if !vocabulary.is_parent_kind(&placement.kind) {
                return Err(Error::ParentKind);
            }
        }
        let priority = self
            .priority
            .unwrap_or_else(|| vocabulary.default_task_priority());
        let fields = [
            ("title", self.title.0.into()),
            ("status", vocabulary.initial_status().as_str().to_owned()),
            ("priority", priority.as_str().to_owned()),
            ("reporter", reporter.to_string()),
        ]
        .map(|(field, text)| (crate::field(field), trail_jcs::Value::String(text)))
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
