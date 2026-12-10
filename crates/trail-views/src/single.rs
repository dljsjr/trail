use std::collections::{BTreeMap, BTreeSet};

use trail_entity::Task;
use trail_id::EntityId;
use trail_identity_labels::{Identities, IdentityNames};
use trail_keys::{DisplayKeys, TaskKeyEntry};
use trail_schema::Schema;
use trail_task_md::TaskFile;

use crate::{
    Error, Label, State, TaskRow, TaskSummary, TaskView,
    conflicts::labeled,
    file::task_file,
    state::{task_peers, task_summary_with_key, task_view_with_key},
};

impl TaskRow<'_> {
    pub fn view(self, schema: &Schema) -> Result<TaskView, Error> {
        let state = self.state;
        let task = &self.read().entity;
        let entries = state.key_entries();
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
            |id| state.project_state().identity(id).is_some(),
        ))
    }

    pub fn edit_file(self, entries: &[TaskKeyEntry<'_>], identities: &Identities<'_>) -> TaskFile {
        let task = &self.read().entity;
        let labels = identities.labels().collect();
        let summary = focused_summary(task, self.entry, entries, &labels);
        let conflicts = labeled(&task.conflicts, &labels);
        task_file(&summary, task.legacy_keys.as_deref(), &conflicts)
    }
}

impl State {
    pub fn proposed_task_summary(
        &self,
        task: &Task,
        new_author: Option<(EntityId, IdentityNames<'_>)>,
    ) -> TaskSummary {
        let entry = self.key_entry(task);
        let entries = self.entries_including(entry);
        let identities = self.identity_names_including(new_author);
        let labels = [task.assignee, task.reporter]
            .into_iter()
            .filter_map(|id| identities.label(id).map(|label| (id, label)))
            .collect();
        focused_summary(task, entry, &entries, &labels)
    }

    fn entries_including<'a>(&'a self, proposed: TaskKeyEntry<'a>) -> Vec<TaskKeyEntry<'a>> {
        self.tasks()
            .filter(|task| task.id != proposed.id)
            .map(|task| self.key_entry(task))
            .chain([proposed])
            .collect()
    }
}

fn focused_summary(
    task: &Task,
    entry: TaskKeyEntry<'_>,
    entries: &[TaskKeyEntry<'_>],
    identities: &BTreeMap<EntityId, String>,
) -> TaskSummary {
    let display = DisplayKeys::new(entries);
    let key = display.key_for(&entry);
    let peers: BTreeSet<_> = task_peers(task).collect();
    let keys = entries
        .iter()
        .filter(|entry| peers.contains(&entry.id))
        .map(|entry| (entry.id, display.key_for(entry)))
        .collect();
    task_summary_with_key(task, &key, project(task, entry), &keys, identities)
}

fn project(task: &Task, entry: TaskKeyEntry<'_>) -> Label {
    Label {
        id: task.placement.project,
        name: entry.project_key.map(ToString::to_string),
    }
}
