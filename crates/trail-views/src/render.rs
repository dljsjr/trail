use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

use trail_citation::{show, task_form};
use trail_entity::Task;
use trail_id::EntityId;
use trail_payload::Part;
use trail_schema::{TaskKind, fields};

use crate::{Error, Label, ParentCycle, TaskSummary};

pub(crate) struct TaskLabels {
    pub key: String,
    pub project: Option<Label>,
    pub parent: Option<Label>,
    pub kind: TaskKind,
    pub divergent: Option<ParentCycle>,
    pub peers: BTreeMap<EntityId, String>,
}

pub(crate) fn task_peers(task: &Task) -> impl Iterator<Item = EntityId> + '_ {
    task.relations.values().flatten().copied()
}

pub(crate) fn task_summary_with_key(
    task: &Task,
    labels: TaskLabels,
    identities: &BTreeMap<EntityId, String>,
    mut citation_key: impl FnMut(EntityId) -> Result<Option<String>, Error>,
) -> Result<TaskSummary, Error> {
    let identity = |id| Label::of(id, identities);
    Ok(TaskSummary {
        id: task.id,
        key: labels.key,
        project: labels.project,
        kind: labels.kind,
        parent: labels.parent,
        divergent: labels.divergent,
        title: show_task_part(
            &Part::Field(fields::TITLE),
            task.title.as_str(),
            &mut citation_key,
        )?
        .into_owned(),
        status: task.status.clone(),
        priority: task.priority.clone(),
        resolution: task.resolution.clone(),
        assignee: identity(task.assignee),
        reporter: identity(task.reporter),
        body: show_task_part(&Part::Body, &task.body, citation_key)?.into_owned(),
        relations: task
            .relations
            .iter()
            .map(|(relation, peers)| (relation.clone(), labels_in_order(peers, &labels.peers)))
            .collect(),
        created_at: task.created_at,
        updated_at: task.updated_at,
    })
}

pub(crate) fn show_task_part<'text>(
    part: &Part,
    text: &'text str,
    key: impl FnMut(EntityId) -> Result<Option<String>, Error>,
) -> Result<Cow<'text, str>, Error> {
    match task_form(part) {
        Some(form) => show(form, text, key),
        None => Ok(Cow::Borrowed(text)),
    }
}

/// The label of each of `ids`, in the order of what they show.
fn labels_in_order(ids: &BTreeSet<EntityId>, names: &BTreeMap<EntityId, String>) -> Vec<Label> {
    let mut labels: Vec<_> = ids.iter().map(|&id| Label::of(id, names)).collect();
    labels.sort_by_cached_key(Label::full);
    labels
}
