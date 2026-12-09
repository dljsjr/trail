use trail_keys::DisplayKeys;
use trail_schema::Schema;

use crate::{Error, Label, TaskRow, TaskView, state::task_view_with_key};

impl TaskRow<'_> {
    pub fn view(self, schema: &Schema) -> Result<TaskView, Error> {
        let task = &self.read().entity;
        let entries = self
            .state
            .tasks()
            .filter(|peer| peer.id != task.id)
            .map(|peer| self.state.key_entry(peer))
            .chain([Ok(self.entry)])
            .collect::<Result<Vec<_>, Error>>()?;
        let display = DisplayKeys::new(&entries);
        let key = display.key_for(&self.entry);
        let keys = display.display_keys();
        let identities = self.state.identity_labels();
        let mut rules = self
            .state
            .rule_conflicts(schema, &keys, |id| id == task.id)?;
        task_view_with_key(
            task,
            &key,
            Label {
                id: task.placement.project,
                name: Some(self.entry.project_key.to_string()),
            },
            &keys,
            &identities,
            rules.remove(&task.id).unwrap_or_default(),
        )
    }
}
