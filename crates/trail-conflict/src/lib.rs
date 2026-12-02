//! Concurrent conflict detection (storage spec 12.3 to 12.6, SDD 6.2): what a
//! merge appends to the united log of one entity.

use std::collections::BTreeSet;

use trail_id::{EntityId, OpId};
use trail_log::{Entry, Log};
use trail_name::TypeName;
use trail_op::{CanonicalObject, EntityType, OpKind, Operation, Record, Source};
use trail_opindex::{Causality, NotIntroduced};
use trail_payload::{
    Part, PartValue, Payload, Resolution, Resolve, Target, encode_concurrent_conflict,
    encode_resolve,
};
use trail_projection::{Projection, project};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Can't merge {entity_type} {entity}: it has changes from a newer version of Trail")]
    NewerData {
        entity_type: TypeName,
        entity: EntityId,
    },
    #[error(transparent)]
    Causality(#[from] NotIntroduced),
    #[error(transparent)]
    Encode(#[from] trail_op::Error),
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
    let changed_on_both = added.iter().all(|side| !side.is_empty());
    if changed_on_both && projection.holds_newer_data {
        return Err(Error::NewerData {
            entity_type: projection.entity_type,
            entity: projection.entity,
        });
    }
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
        let Some((_, payload)) = entry.understood() else {
            continue;
        };
        let targets = match payload {
            Payload::Conflict(conflict) => &conflict.targets,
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

fn observe(
    merged: &Log,
    projection: &Projection,
    part: &Part,
    causality: &impl Causality,
) -> Result<Option<Record>, Error> {
    let on: Vec<Setting> = merged
        .entries()
        .iter()
        .filter_map(|entry| {
            let value = entry.understood()?.1.value_for(part)?;
            Some(Setting { entry, value })
        })
        .collect();
    let heads = heads(&on, causality)?;
    if heads.len() < 2 {
        return Ok(None);
    }
    let base = base(&on, &heads, causality)?;
    let mut sides: Vec<&Setting> = Vec::new();
    for &head in &heads {
        if head.value != base.value && sides.iter().all(|side| side.value != head.value) {
            sides.push(head);
        }
    }
    let target = Target {
        entity: merged.entity(),
        part: part.clone(),
    };
    let parents: Vec<&Entry> = heads.iter().map(|head| head.entry).collect();
    let ids: Vec<OpId> = parents.iter().map(|entry| entry.record().id()).collect();
    match sides.as_slice() {
        [] => Ok(None),
        [side] if projection.value_for(part).as_ref() == Some(&side.value) => Ok(None),
        [side] => {
            let (_, payload) = side.entry.understood().expect("a setting is understood");
            let resolve = Resolve {
                parents: ids,
                resolution: Resolution::Sets {
                    entity: target.entity,
                    assignment: payload
                        .assignment()
                        .expect("a head that differs from the base isn't the create"),
                },
            };
            let payload = encode_resolve(&resolve)?;
            merge_made(merged, OpKind::Resolve, payload, Vec::new(), &parents)
        }
        _ => {
            let payload = encode_concurrent_conflict(&target, &ids, base.entry.record().id())?;
            merge_made(merged, OpKind::Conflict, payload, Vec::new(), &parents)
        }
    }
}

/// An operation of storage spec 12.6, which names `named` in its parents and
/// its `resolves`; `None` if the log holds it already.
fn merge_made(
    merged: &Log,
    kind: OpKind,
    payload: CanonicalObject,
    resolves: Vec<OpId>,
    named: &[&Entry],
) -> Result<Option<Record>, Error> {
    let lamport = named.iter().map(|entry| entry.record().lamport()).max();
    let ts = named
        .iter()
        .filter_map(|entry| Some(entry.understood()?.0.ts))
        .max();
    let record = Operation {
        entity_type: EntityType::from_name(merged.entity_type().as_str())
            .expect("a log that can be merged has a known type"),
        kind,
        entity: Some(merged.entity()),
        lamport: lamport.expect("a merge-made operation names others") + 1,
        resolves,
        nonce: None,
        ts: ts.expect("a merge-made operation names others"),
        author: None,
        source: Source::Merge,
        meta: None,
        payload,
    }
    .encode()?;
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
fn base<'a, 'log>(
    on: &'a [Setting<'log>],
    heads: &[&Setting],
    causality: &impl Causality,
) -> Result<&'a Setting<'log>, Error> {
    'next: for candidate in on.iter().rev() {
        for head in heads {
            if !precedes(causality, candidate, head)? {
                continue 'next;
            }
        }
        return Ok(candidate);
    }
    unreachable!("every operation of a log follows its create")
}

fn precedes(causality: &impl Causality, a: &Setting, b: &Setting) -> Result<bool, Error> {
    Ok(causality.precedes(a.entry.record(), b.entry.record())?)
}
