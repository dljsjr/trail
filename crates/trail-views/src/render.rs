use std::collections::{BTreeMap, BTreeSet};

use trail_entity::Task;
use trail_id::EntityId;
use trail_schema::TaskKind;

use crate::{Label, ParentCycle, TaskSummary};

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
) -> TaskSummary {
    let identity = |id| Label::of(id, identities);
    TaskSummary {
        id: task.id,
        key: labels.key,
        project: labels.project,
        kind: labels.kind,
        parent: labels.parent,
        divergent: labels.divergent,
        title: task.title.clone(),
        status: task.status.clone(),
        priority: task.priority.clone(),
        resolution: task.resolution.clone(),
        assignee: identity(task.assignee),
        reporter: identity(task.reporter),
        body: task.body.clone(),
        relations: task
            .relations
            .iter()
            .map(|(relation, peers)| (relation.clone(), labels_in_order(peers, &labels.peers)))
            .collect(),
        created_at: task.created_at,
        updated_at: task.updated_at,
    }
}

/// The label of each of `ids`, in the order of what they show.
fn labels_in_order(ids: &BTreeSet<EntityId>, names: &BTreeMap<EntityId, String>) -> Vec<Label> {
    let mut labels: Vec<_> = ids.iter().map(|&id| Label::of(id, names)).collect();
    labels.sort_by_cached_key(Label::full);
    labels
}
