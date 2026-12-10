use std::collections::{BTreeMap, BTreeSet};

use trail_entity::Task;
use trail_id::EntityId;
use trail_identity_labels::IdentityNames;
use trail_keys::{DisplayKeys, TaskKeyEntry};
use trail_schema::Schema;

use crate::{
    Error, Label, State, TaskRow, TaskSummary, TaskView,
    state::{task_summary_with_key, task_view_with_key},
};

impl TaskRow<'_> {
    pub fn view(self, schema: &Schema) -> Result<TaskView, Error> {
        let state = self.state;
        let task = &self.read().entity;
        let entries = state.key_entries()?;
        let display = DisplayKeys::new(&entries);
        let key = display.key_for(&self.entry);
        let keys = display.display_keys();
        let identities = state.identity_labels();
        let mut rules = state.rule_conflicts(schema, &keys, |id| id == task.id)?;
        Ok(task_view_with_key(
            task,
            &key,
            project(task, self.entry),
            &keys,
            &identities,
            rules.remove(&task.id).unwrap_or_default(),
        ))
    }
}

impl State {
    pub fn proposed_task_summary(
        &self,
        task: &Task,
        new_author: Option<(EntityId, IdentityNames<'_>)>,
    ) -> Result<TaskSummary, Error> {
        let entry = self.key_entry(task)?;
        let entries = self.entries_including(entry)?;
        let display = DisplayKeys::new(&entries);
        let key = display.key_for(&entry);
        let peers: BTreeSet<_> = task
            .relations
            .values()
            .flatten()
            .copied()
            .chain(task.placement.parent)
            .collect();
        let keys = entries
            .iter()
            .filter(|entry| peers.contains(&entry.id))
            .map(|entry| (entry.id, display.key_for(entry)))
            .collect::<BTreeMap<_, _>>();
        let identities = self.identity_names_including(new_author);
        let labels = [task.assignee, task.reporter]
            .into_iter()
            .filter_map(|id| identities.label(id).map(|label| (id, label)))
            .collect();
        Ok(task_summary_with_key(
            task,
            &key,
            project(task, entry),
            &keys,
            &labels,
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

fn project(task: &Task, entry: TaskKeyEntry<'_>) -> Label {
    Label {
        id: task.placement.project,
        name: Some(entry.project_key.to_string()),
    }
}
