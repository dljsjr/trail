//! Concurrent conflict detection (storage spec 12.3 to 12.6, SDD 6.2): what a
//! merge appends to the united log of one entity.

use std::collections::BTreeSet;

use trail_id::{EntityId, OpId};
use trail_log::{Entry, Log, ObservedConflict};
use trail_op::{
    CanonicalObject, OpKind, Operation, OperationData, Origin, Record, Source, SpecInt, Subject,
};
use trail_payload::{
    Assignment, Conflict, ConflictPart, Part, PartValue, Payload, Resolution, Resolve, Target,
    encode_concurrent_conflict, encode_resolve,
};
use trail_projection::{Projection, project};
use trail_recovery::{Recover, Recovery};

mod causality;

pub use causality::{Causality, NotIntroduced};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Causality(#[from] NotIntroduced),
    #[error("No change comes before every side of `{part}` in item {entity}")]
    NoBase { entity: EntityId, part: Part },
    #[error("A relation in item {0} has more than one non-base value")]
    RelationConflict(EntityId),
    #[error(
        "Trail data is damaged: a merge changed `{part}` in item {entity}, which no one had changed"
    )]
    UnwrittenMergeValue { entity: EntityId, part: Part },
    #[error("A conflict in item {entity} names the change {change}, which the item doesn't have")]
    UnknownChange { entity: EntityId, change: OpId },
    #[error("A merge of item {0} names no changes")]
    NoMergeInputs(EntityId),
    #[error("The history is too long to merge another change")]
    Lamport(#[from] trail_op::InvalidSpecInt),
    #[error(transparent)]
    Encode(#[from] trail_op::Error),
}

impl Recover for Error {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::Causality(_)
            | Self::NoBase { .. }
            | Self::RelationConflict(_)
            | Self::UnknownChange { .. }
            | Self::NoMergeInputs(_) => Some(Recovery::Bug),
            Self::Encode(_) | Self::Lamport(_) | Self::UnwrittenMergeValue { .. } => None,
        }
    }
}

/// The operations that a merge appends to `merged`, the united log of one
/// entity. `added` holds, for each side of the merge, the operations that its
/// log has and the other's lacks.
pub fn detect(
    merged: &Log,
    added: [&BTreeSet<OpId>; 2],
    causality: &impl Causality,
) -> Result<Vec<Record>, Error> {
    let projection = project(merged);
    let [ours, theirs] = added.map(|side| touched(merged, side));
    let mut appended = Vec::new();
    for part in ours.intersection(&theirs) {
        appended.extend(observe(merged, &projection, part, causality)?);
    }
    Ok(appended)
}

/// The parts that the operations `ids` of `merged` touch (spec 4.8): those
/// they set, and those of this entity that their conflicts and resolves name.
fn touched(merged: &Log, ids: &BTreeSet<OpId>) -> BTreeSet<Part> {
    let mut parts = BTreeSet::new();
    for entry in merged.entries() {
        if !ids.contains(&entry.record().id()) {
            continue;
        }
        let payload = entry.payload();
        let targets = match payload {
            Payload::Conflict(conflict) => {
                parts.insert(Part::from(&conflict.part));
                continue;
            }
            Payload::Resolve(Resolve {
                resolution: Resolution::Closes(targets),
                ..
            }) => targets,
            _ => {
                parts.extend(payload.assignment().map(|assignment| assignment.part()));
                continue;
            }
        };
        let own = targets
            .iter()
            .filter(|target| target.entity == merged.entity());
        parts.extend(own.map(|target| target.part.clone()));
    }
    parts
}

/// An operation that sets the examined part, and the value it gives it.
struct Setting<'a> {
    entry: &'a Entry,
    value: PartValue,
}

/// What the merge appends for one examined part: the conflict of spec 12.5 if
/// the part is in conflict, and the resolve of spec 12.6 items 2 and 3 if it
/// gives a value or closes stale observations.
fn observe(
    merged: &Log,
    projection: &Projection,
    part: &Part,
    causality: &impl Causality,
) -> Result<Vec<Record>, Error> {
    // What merges wrote isn't judged: only what someone wrote can disagree.
    let on: Vec<Setting> = merged
        .entries()
        .iter()
        .filter(|entry| !made_by_merge(entry))
        .filter_map(|entry| {
            let value = entry.payload().value_for(part)?;
            Some(Setting { entry, value })
        })
        .collect();
    let heads = heads(&on, causality)?;
    let parents: Vec<&Entry> = heads.iter().map(|head| head.entry).collect();
    let target = Target {
        entity: merged.entity(),
        part: part.clone(),
    };
    let (conflict, value) = match judge(&target, &on, &heads, causality)? {
        Judgement::Conflicted { base } => {
            (concurrent_conflict(merged, &target, &parents, base)?, None)
        }
        // A value that a merge gave can be last in log order, so the part may
        // show another value than the one it merges to.
        Judgement::Clean(to) if projection.value_for(part).as_ref() != Some(&to.value) => {
            // Only the create sets a part without an assignment. The part can
            // differ from it with no other write only if a merge invented a value.
            let assignment =
                to.entry
                    .payload()
                    .assignment()
                    .ok_or_else(|| Error::UnwrittenMergeValue {
                        entity: target.entity,
                        part: part.clone(),
                    })?;
            (None, Some(assignment))
        }
        Judgement::Clean(_) => (None, None),
    };
    let stale = stale(merged, projection, &target, &heads, causality)?;
    let resolve = merge_resolve(merged, target, &parents, value, &stale)?;
    Ok(conflict.into_iter().chain(resolve).collect())
}

/// What spec 12.4 makes of the heads of a part.
enum Judgement<'a, 'log> {
    /// A clean merge to the value that this head gives.
    Clean(&'a Setting<'log>),
    Conflicted {
        base: &'a Setting<'log>,
    },
}

fn judge<'a, 'log>(
    target: &Target,
    on: &'a [Setting<'log>],
    heads: &[&'a Setting<'log>],
    causality: &impl Causality,
) -> Result<Judgement<'a, 'log>, Error> {
    if let [head] = heads {
        return Ok(Judgement::Clean(head));
    }
    let base = base(on, heads, causality)?.ok_or_else(|| Error::NoBase {
        entity: target.entity,
        part: target.part.clone(),
    })?;
    Ok(match (sides(heads, base).as_slice(), heads) {
        // With no side left, every head gives the base's value.
        ([], [head, ..]) | ([head], _) => Judgement::Clean(head),
        _ => Judgement::Conflicted { base },
    })
}

/// The conflict of spec 12.5; `None` if the log holds it already.
fn concurrent_conflict(
    merged: &Log,
    target: &Target,
    parents: &[&Entry],
    base: &Setting,
) -> Result<Option<Record>, Error> {
    let part = match &target.part {
        Part::Field(name) => ConflictPart::Field(name.clone()),
        Part::Body => ConflictPart::Body,
        Part::Relation(_) => return Err(Error::RelationConflict(target.entity)),
    };
    let payload = encode_concurrent_conflict(
        target.entity,
        &Conflict {
            part,
            parents: ids(parents),
            base: base.entry.record().id(),
        },
    )?;
    merge_made(merged, OpKind::Conflict, payload, parents, &[])
}

/// The resolve of spec 12.6 items 2 and 3, which gives the part `value` or
/// only closes `stale`; `None` if it would do neither, or the log holds it
/// already.
fn merge_resolve(
    merged: &Log,
    target: Target,
    parents: &[&Entry],
    value: Option<Assignment>,
    stale: &[&Entry],
) -> Result<Option<Record>, Error> {
    let mut follows = parents.to_vec();
    let resolution = match value {
        Some(assignment) => {
            // A part shows the value of the last operation in log order, so this
            // one must come after every value that a merge gave the part before.
            follows.extend(merged.entries().iter().filter(|entry| {
                made_by_merge(entry) && entry.payload().value_for(&target.part).is_some()
            }));
            Resolution::Sets {
                entity: target.entity,
                assignment,
            }
        }
        None if stale.is_empty() => return Ok(None),
        None => Resolution::Closes(vec![target]),
    };
    let payload = encode_resolve(&Resolve {
        parents: ids(parents),
        resolution,
    })?;
    merge_made(merged, OpKind::Resolve, payload, &follows, stale)
}

fn made_by_merge(entry: &Entry) -> bool {
    entry.record().operation().origin().source() == Source::Merge
}

fn ids(entries: &[&Entry]) -> Vec<OpId> {
    entries.iter().map(|entry| entry.record().id()).collect()
}

/// The heads whose values differ from the base's, one for each such value
/// (spec 12.4 rule 3).
fn sides<'a, 'log>(heads: &[&'a Setting<'log>], base: &Setting) -> Vec<&'a Setting<'log>> {
    let mut sides: Vec<&Setting> = Vec::new();
    // `==` on values is equality of their canonical bytes: an object keeps its
    // members in canonical order, and a number is its IEEE double.
    for &head in heads {
        if head.value != base.value && sides.iter().all(|side| side.value != head.value) {
            sides.push(head);
        }
    }
    sides
}

/// The open concurrent conflicts on `target` that are stale (spec 12.6 item 3).
fn stale<'log>(
    merged: &'log Log,
    projection: &Projection,
    target: &Target,
    heads: &[&Setting],
    causality: &impl Causality,
) -> Result<Vec<&'log Entry>, Error> {
    let mut stale = Vec::new();
    for open in &projection.open_conflicts {
        if open.targets(&target.part) && is_stale(merged, open, heads, causality)? {
            stale.push(named(merged, open.id)?);
        }
    }
    Ok(stale)
}

/// Whether the writes moved on from what `open` observed: a head doesn't
/// follow its base, or a head that isn't one of its parents follows one.
fn is_stale(
    merged: &Log,
    open: &ObservedConflict,
    heads: &[&Setting],
    causality: &impl Causality,
) -> Result<bool, Error> {
    let base = named(merged, open.base_rank.1)?.record();
    for head in heads {
        let head = head.entry.record();
        if !causality.precedes(base, head)? {
            return Ok(true);
        }
        if open.parents.contains(&head.id()) {
            continue;
        }
        for &parent in &open.parents {
            if causality.precedes(named(merged, parent)?.record(), head)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// The change `id`, which a conflict of `merged` is or names.
fn named(merged: &Log, id: OpId) -> Result<&Entry, Error> {
    merged
        .entries()
        .iter()
        .find(|entry| entry.record().id() == id)
        .ok_or(Error::UnknownChange {
            entity: merged.entity(),
            change: id,
        })
}

/// An operation of storage spec 12.6, which names `parents` and closes
/// `resolved`; `None` if the log holds it already.
fn merge_made(
    merged: &Log,
    kind: OpKind,
    payload: CanonicalObject,
    parents: &[&Entry],
    resolved: &[&Entry],
) -> Result<Option<Record>, Error> {
    let (last, ts) = parents
        .iter()
        .chain(resolved)
        .map(|entry| {
            let record = entry.record();
            (record.lamport(), record.operation().ts)
        })
        .reduce(|(last, ts), (other_last, other_ts)| (last.max(other_last), ts.max(other_ts)))
        .ok_or(Error::NoMergeInputs(merged.entity()))?;
    let operation = Operation::new(
        merged.entity_type(),
        kind,
        Subject::Change(merged.entity()),
        Origin::Merge,
        OperationData {
            lamport: SpecInt::try_from(last + 1)?,
            resolves: resolved.iter().map(|entry| entry.record().id()).collect(),
            ts,
            payload,
        },
    )?;
    let record = operation.encode()?;
    let held = merged
        .entries()
        .iter()
        .any(|entry| entry.record().id() == record.id());
    Ok((!held).then_some(record))
}

/// The operations of `on` that no other one causally follows.
fn heads<'a, 'log>(
    on: &'a [Setting<'log>],
    causality: &impl Causality,
) -> Result<Vec<&'a Setting<'log>>, Error> {
    let mut heads: Vec<&Setting> = Vec::new();
    // Newest first, as causal order mostly agrees with log order, so that most
    // operations are followed by a head that is already known.
    'next: for candidate in on.iter().rev() {
        for head in &heads {
            if precedes(causality, candidate, head)? {
                continue 'next;
            }
        }
        // A head can precede a candidate only in a history that was rewritten.
        let mut kept = vec![candidate];
        for head in heads {
            if !precedes(causality, head, candidate)? {
                kept.push(head);
            }
        }
        heads = kept;
    }
    Ok(heads)
}

/// The last operation of `on`, in log order, that every head causally follows.
/// A causality that is right gives one: every head follows the create.
fn base<'a, 'log>(
    on: &'a [Setting<'log>],
    heads: &[&Setting],
    causality: &impl Causality,
) -> Result<Option<&'a Setting<'log>>, Error> {
    'next: for candidate in on.iter().rev() {
        for head in heads {
            if !precedes(causality, candidate, head)? {
                continue 'next;
            }
        }
        return Ok(Some(candidate));
    }
    Ok(None)
}

fn precedes(causality: &impl Causality, a: &Setting, b: &Setting) -> Result<bool, Error> {
    Ok(causality.precedes(a.entry.record(), b.entry.record())?)
}
