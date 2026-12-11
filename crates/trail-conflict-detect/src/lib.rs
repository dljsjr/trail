//! Concurrent conflict detection: what a merge appends to the united log of one
//! entity. Clones that merge the same commits must append the same bytes, so
//! the result depends only on the logs and on causality.

use std::{collections::BTreeSet, iter};

use nonempty::NonEmpty;
use trail_id::{EntityId, OpId};
use trail_log::{Entry, Log, ObservedConflict};
use trail_op::{CanonicalObject, ChangeKind, Operation, OperationData, Record, Source, SpecInt};
use trail_payload::{
    Assignment, AssignmentRef, Conflict, ConflictPart, Part, PartValueRef, Payload, Resolve,
    Target, encode_assignment, encode_concurrent_conflict, encode_resolve,
};
use trail_recovery::{Classified, Recover, Recovery};

mod causality;

pub use causality::{Causality, NotIntroduced};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Causality(Classified),
    #[error("No change comes before every side of `{part}` in item {entity}")]
    NoBase { entity: EntityId, part: Part },
    #[error(
        "Trail data is damaged: a merge changed `{part}` in item {entity}, which no one had changed"
    )]
    UnwrittenMergeValue { entity: EntityId, part: Part },
    #[error("The history is too long to merge another change")]
    Lamport(#[from] trail_op::InvalidSpecInt),
    #[error(transparent)]
    Encode(#[from] trail_op::Error),
}

impl Recover for Error {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::Causality(error) => error.recovery(),
            Self::NoBase { .. } => Some(Recovery::Bug),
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
    let [ours, theirs] = added.map(|side| touched(merged, side));
    let mut shared = ours.intersection(&theirs).peekable();
    if shared.peek().is_none() {
        return Ok(Vec::new());
    }

    let mut appended = Vec::new();
    for part in shared {
        appended.extend(observe(merged, part, causality)?);
    }
    Ok(appended)
}

/// The parts that the operations `ids` of `merged` touch: those they set, and
/// those that their conflicts and resolves name.
fn touched(merged: &Log, ids: &BTreeSet<OpId>) -> BTreeSet<Part> {
    let mut parts = BTreeSet::new();
    for entry in merged.entries() {
        if !ids.contains(&entry.record().id()) {
            continue;
        }
        match entry.payload() {
            Payload::Conflict(conflict) => {
                parts.insert(Part::from(&conflict.part));
            }
            Payload::Resolve(resolve) => {
                parts.extend(resolve.targets.iter().map(|target| target.part.clone()))
            }
            payload => parts.extend(payload.assignment_ref().map(AssignmentRef::part)),
        }
    }
    parts
}

/// An operation that sets the examined part, and the value it gives it.
struct Setting<'a> {
    entry: &'a Entry,
    value: PartValueRef<'a>,
}

/// The operations that a merge appends for a part that both sides touched: a
/// conflict if its heads disagree, and where needed a write of its merged value
/// or a resolve that closes outdated conflicts.
fn observe(merged: &Log, part: &Part, causality: &impl Causality) -> Result<Vec<Record>, Error> {
    let target = Target {
        entity: merged.entity(),
        part: part.clone(),
    };
    // What merges wrote isn't judged: only what someone wrote can disagree.
    let mut on = merged
        .entries()
        .iter()
        .filter(|entry| !made_by_merge(entry))
        .filter_map(|entry| {
            let value = entry.payload().value_for(part)?;
            Some(Setting { entry, value })
        });
    let on = NonEmpty {
        head: on.next().ok_or_else(|| no_base(&target))?,
        tail: on.collect(),
    };
    let heads = heads(&on, causality)?;
    let current = || {
        merged
            .entries()
            .iter()
            .rev()
            .find_map(|entry| entry.payload().value_for(part))
    };
    let (conflict, value) = match judge(&target, &on, &heads, causality)? {
        Judgement::Conflicted { part, base } => {
            (concurrent_conflict(merged, part, &heads, base)?, None)
        }
        // A value that a merge gave can be last in log order, so the part may
        // show another value than the one it merges to.
        Judgement::Clean(to) if current().as_ref() != Some(&to.value) => {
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
    let stale = stale(merged, &target, &heads, causality)?;
    let update = merge_update(merged, target, &heads, value, &stale)?;
    Ok(conflict.into_iter().chain(update).collect())
}

/// The outcome for a part, decided from its heads: the writes of it that no
/// other write follows.
enum Judgement<'a, 'log> {
    /// A clean merge to the value that this head gives.
    Clean(&'a Setting<'log>),
    Conflicted {
        part: ConflictPart,
        base: &'a Setting<'log>,
    },
}

fn no_base(target: &Target) -> Error {
    Error::NoBase {
        entity: target.entity,
        part: target.part.clone(),
    }
}

fn judge<'a, 'log>(
    target: &Target,
    on: &'a NonEmpty<Setting<'log>>,
    heads: &NonEmpty<&'a Setting<'log>>,
    causality: &impl Causality,
) -> Result<Judgement<'a, 'log>, Error> {
    if heads.tail.is_empty() {
        return Ok(Judgement::Clean(heads.head));
    }
    let base = base(on, heads, causality)?.ok_or_else(|| no_base(target))?;
    let part = match &target.part {
        Part::Field(name) => ConflictPart::Field(name.clone()),
        Part::Body => ConflictPart::Body,
        Part::Parent => ConflictPart::Parent,
        // All relation writes different from the base give the same boolean.
        Part::Relation(_) => {
            return Ok(Judgement::Clean(
                heads
                    .iter()
                    .copied()
                    .find(|head| head.value != base.value)
                    .unwrap_or(heads.head),
            ));
        }
    };
    Ok(match sides(heads, base).as_slice() {
        [] => Judgement::Clean(heads.head),
        [head] => Judgement::Clean(head),
        _ => Judgement::Conflicted { part, base },
    })
}

/// The conflict between the heads `parents`; `None` if the log holds it already.
fn concurrent_conflict(
    merged: &Log,
    part: ConflictPart,
    heads: &NonEmpty<&Setting>,
    base: &Setting,
) -> Result<Option<Record>, Error> {
    let payload = encode_concurrent_conflict(
        merged.entity(),
        &Conflict {
            part,
            parents: ids(heads),
            base: base.entry.record().id(),
        },
    )?;
    merge_made(
        merged,
        ChangeKind::Conflict,
        payload,
        heads,
        iter::empty(),
        &[],
    )
}

fn merge_update(
    merged: &Log,
    target: Target,
    heads: &NonEmpty<&Setting>,
    value: Option<Assignment>,
    stale: &[&Entry],
) -> Result<Option<Record>, Error> {
    match value {
        Some(assignment) => {
            // A part shows the value of the last operation in log order, so this
            // one must come after every value that a merge gave the part before.
            let earlier = merged.entries().iter().filter(|entry| {
                made_by_merge(entry) && entry.payload().value_for(&target.part).is_some()
            });
            let (kind, payload) = encode_assignment(assignment)?;
            merge_made(merged, kind, payload, heads, earlier, stale)
        }
        None if stale.is_empty() => Ok(None),
        None => {
            let payload = encode_resolve(&Resolve {
                parents: ids(heads),
                targets: vec![target],
            })?;
            merge_made(
                merged,
                ChangeKind::Resolve,
                payload,
                heads,
                iter::empty(),
                stale,
            )
        }
    }
}

fn made_by_merge(entry: &Entry) -> bool {
    entry.record().operation().origin().source() == Source::Merge
}

fn ids(heads: &NonEmpty<&Setting>) -> Vec<OpId> {
    heads.iter().map(|head| head.entry.record().id()).collect()
}

/// The heads whose values differ from the base's, one for each such value. A
/// head with the base's value changed nothing.
fn sides<'a, 'log>(heads: &NonEmpty<&'a Setting<'log>>, base: &Setting) -> Vec<&'a Setting<'log>> {
    let mut sides: Vec<&Setting> = Vec::new();
    // `==` on values is equality of their canonical bytes: an object keeps its
    // members in canonical order, and a number is its IEEE double.
    for &head in heads.iter() {
        if head.value != base.value && sides.iter().all(|side| side.value != head.value) {
            sides.push(head);
        }
    }
    sides
}

/// The open concurrent conflicts on `target` that are stale.
fn stale<'log>(
    merged: &'log Log,
    target: &Target,
    heads: &NonEmpty<&Setting>,
    causality: &impl Causality,
) -> Result<Vec<&'log Entry>, Error> {
    let mut stale = Vec::new();
    for open in merged.open_conflicts() {
        if open.display.targets(&target.part) && is_stale(&open, heads, causality)? {
            stale.push(open.entry());
        }
    }
    Ok(stale)
}

/// Whether the writes moved on from what `open` observed: a head doesn't
/// follow its base, or a head that isn't one of its parents follows one.
fn is_stale(
    open: &ObservedConflict<'_>,
    heads: &NonEmpty<&Setting>,
    causality: &impl Causality,
) -> Result<bool, Error> {
    let base = open.base().record();
    for head in heads.iter() {
        let head = head.entry.record();
        if !precedes(causality, base, head)? {
            return Ok(true);
        }
        if open.parents().any(|entry| entry.record().id() == head.id()) {
            continue;
        }
        for parent in open.parents() {
            if precedes(causality, parent.record(), head)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// An operation that a merge appends, or `None` if already in the log. It has no
/// author or nonce, and its times come from what it follows, so that two merges
/// that observe the same thing append the same bytes.
fn merge_made<'a>(
    merged: &Log,
    kind: ChangeKind,
    payload: CanonicalObject,
    heads: &NonEmpty<&Setting<'a>>,
    earlier: impl Iterator<Item = &'a Entry>,
    resolved: &[&'a Entry],
) -> Result<Option<Record>, Error> {
    let first = heads.head.entry.record();
    let (last, ts) = heads
        .tail
        .iter()
        .map(|head| head.entry)
        .chain(earlier)
        .chain(resolved.iter().copied())
        .fold(
            (first.lamport(), first.operation().ts),
            |(last, ts), entry| {
                let record = entry.record();
                (last.max(record.lamport()), ts.max(record.operation().ts))
            },
        );
    let operation = Operation::merge(
        merged.entity_type(),
        merged.entity(),
        kind,
        OperationData {
            lamport: SpecInt::try_from(last + 1)?,
            resolves: resolved.iter().map(|entry| entry.record().id()).collect(),
            ts,
            payload,
        },
    );
    let record = operation.encode()?;
    let held = merged
        .entries()
        .iter()
        .any(|entry| entry.record().id() == record.id());
    Ok((!held).then_some(record))
}

/// The operations of `on` that no other one causally follows.
fn heads<'a, 'log>(
    on: &'a NonEmpty<Setting<'log>>,
    causality: &impl Causality,
) -> Result<NonEmpty<&'a Setting<'log>>, Error> {
    let mut heads = NonEmpty::new(on.last());
    // Newest first, as causal order mostly agrees with log order, so that most
    // operations are followed by a head that is already known.
    'next: for candidate in on.iter().rev().skip(1) {
        for head in heads.iter() {
            if precedes(causality, candidate.entry.record(), head.entry.record())? {
                continue 'next;
            }
        }
        // A head can precede a candidate only in a history that was rewritten.
        let mut kept = NonEmpty::new(candidate);
        for head in heads {
            if !precedes(causality, head.entry.record(), candidate.entry.record())? {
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
    on: &'a NonEmpty<Setting<'log>>,
    heads: &NonEmpty<&Setting>,
    causality: &impl Causality,
) -> Result<Option<&'a Setting<'log>>, Error> {
    'next: for candidate in on.iter().rev() {
        for head in heads.iter() {
            if !precedes(causality, candidate.entry.record(), head.entry.record())? {
                continue 'next;
            }
        }
        return Ok(Some(candidate));
    }
    Ok(None)
}

fn precedes(causality: &impl Causality, a: &Record, b: &Record) -> Result<bool, Error> {
    causality
        .precedes(a, b)
        .map_err(|error| Error::Causality(error.into()))
}
