use std::collections::BTreeMap;

use trail_entity::Task;
use trail_id::EntityId;
use trail_identity_labels::IdentityNames;
use trail_keys::{DisplayKeys, TaskKeyEntry};
use trail_schema::Schema;

use crate::{Error, Label, State, TaskRow, TaskView, state::task_view_with_key};

enum Focus<'a> {
    Stored(TaskRow<'a>),
    Proposed {
        task: &'a Task,
        new_author: Option<IdentityNames<'a>>,
    },
}

impl TaskRow<'_> {
    pub fn view(self, schema: &Schema) -> Result<TaskView, Error> {
        self.state.focused_view(schema, Focus::Stored(self))
    }
}

impl State {
    pub fn proposed_task_view(
        &self,
        schema: &Schema,
        task: &Task,
        new_author: Option<IdentityNames<'_>>,
    ) -> Result<TaskView, Error> {
        self.focused_view(schema, Focus::Proposed { task, new_author })
    }

    pub fn task_keys_for(&self, proposed: &Task) -> Result<BTreeMap<EntityId, String>, Error> {
        let entries = self.entries_including(self.key_entry(proposed)?)?;
        Ok(DisplayKeys::new(&entries).display_keys())
    }

    fn focused_view(&self, schema: &Schema, focus: Focus<'_>) -> Result<TaskView, Error> {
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
        let identities = self.identity_names_including(new_author).labels().collect();
        let mut rules = self.rule_conflicts(schema, proposed, &keys, |id| id == task.id)?;
        task_view_with_key(
            task,
            &key,
            Label {
                id: task.placement.project,
                name: Some(entry.project_key.to_string()),
            },
            &keys,
            &identities,
            rules.remove(&task.id).unwrap_or_default(),
        )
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
