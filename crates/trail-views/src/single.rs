use trail_entity::Task;
use trail_id::EntityId;
use trail_identity_labels::{Identities, IdentityNames};
use trail_keys::{DisplayKeys, TaskKeyEntry};
use trail_schema::Schema;

use crate::{Error, Label, State, TaskRow, TaskView, state::task_view_with_key};

enum Focus<'a> {
    Stored(TaskRow<'a>),
    Proposed {
        task: &'a Task,
        new_author: Option<(EntityId, IdentityNames<'a>)>,
    },
}

pub struct TaskNames<'a> {
    pub keys: Vec<TaskKeyEntry<'a>>,
    pub identities: Identities<'a>,
}

impl<'a> TaskRow<'a> {
    pub fn view(self, schema: &Schema) -> Result<TaskView, Error> {
        self.view_and_names(schema).map(|(view, _)| view)
    }

    pub fn view_and_names(self, schema: &Schema) -> Result<(TaskView, TaskNames<'a>), Error> {
        self.state.focused_view(schema, Focus::Stored(self))
    }
}

impl State {
    pub fn proposed_task_view(
        &self,
        schema: &Schema,
        task: &Task,
        new_author: Option<(EntityId, IdentityNames<'_>)>,
    ) -> Result<TaskView, Error> {
        self.focused_view(schema, Focus::Proposed { task, new_author })
            .map(|(view, _)| view)
    }

    fn focused_view<'a>(
        &'a self,
        schema: &Schema,
        focus: Focus<'a>,
    ) -> Result<(TaskView, TaskNames<'a>), Error> {
        let (task, entry, proposed, new_author) = match focus {
            Focus::Stored(row) => (&row.read().entity, row.entry, None, None),
            Focus::Proposed { task, new_author } => {
                (task, self.key_entry(task)?, Some(task), new_author)
            }
        };
        let entries = match proposed {
            Some(_) => self.entries_including(entry)?,
            None => self.key_entries()?,
        };
        let display = DisplayKeys::new(&entries);
        let key = display.key_for(&entry);
        let keys = display.display_keys();
        let identities = self.identity_names_including(new_author);
        let labels = identities.labels().collect();
        let mut rules = self.rule_conflicts(schema, proposed, &keys, |id| id == task.id)?;
        let view = task_view_with_key(
            task,
            &key,
            Label {
                id: task.placement.project,
                name: Some(entry.project_key.to_string()),
            },
            &keys,
            &labels,
            rules.remove(&task.id).unwrap_or_default(),
        )?;
        Ok((
            view,
            TaskNames {
                keys: entries,
                identities,
            },
        ))
    }

    fn entries_including<'a>(
        &'a self,
        proposed: TaskKeyEntry<'a>,
    ) -> Result<Vec<TaskKeyEntry<'a>>, Error> {
        self.tasks()
            .filter(|task| task.id != proposed.id)
            .map(|task| self.key_entry(task))
            .chain([Ok(proposed)])
            .collect()
    }
}
