use std::collections::{BTreeMap, BTreeSet};

use trail_entity::Task;
use trail_id::EntityId;
use trail_op::EntityType;

use crate::{Label, RuleConflict, TaskSummary, TaskView, conflicts::labeled, rule_conflict};

pub(crate) fn task_peers(task: &Task) -> impl Iterator<Item = EntityId> + '_ {
    task.relations
        .values()
        .flatten()
        .copied()
        .chain(task.placement.parent)
}

pub(crate) fn task_view_with_key(
    task: &Task,
    key: &str,
    project: Label,
    keys: &BTreeMap<EntityId, String>,
    identities: &BTreeMap<EntityId, String>,
    mut rule_conflicts: Vec<RuleConflict>,
    contains: impl Fn(EntityType, EntityId) -> bool,
) -> TaskView {
    let summary = task_summary_with_key(task, key, project, keys, identities);
    rule_conflicts.extend(rule_conflict::missing_references(&summary, contains));
    TaskView {
        summary,
        legacy_keys: task.legacy_keys.clone(),
        conflicts: labeled(&task.conflicts, identities),
        rule_conflicts,
    }
}

pub(crate) fn task_summary_with_key(
    task: &Task,
    key: &str,
    project: Label,
    keys: &BTreeMap<EntityId, String>,
    identities: &BTreeMap<EntityId, String>,
) -> TaskSummary {
    let identity = |id| Label::of(id, identities);
    TaskSummary {
        id: task.id,
        key: key.to_owned(),
        project,
        kind: task.placement.kind.clone(),
        parent: task.placement.parent.map(|id| Label::of(id, keys)),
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
            .map(|(relation, peers)| (relation.clone(), labels_in_order(peers, keys)))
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
