//! Concurrent conflict detection (storage spec 12.3 to 12.6, SDD 6.2): what a
//! merge appends to the united log of one entity.

use std::collections::BTreeSet;

use trail_id::{EntityId, OpId};
use trail_log::{Entry, Log};
use trail_name_grammar::TypeName;
use trail_op::{CanonicalObject, EntityType, OpKind, Operation, Record, Source};
use trail_opindex::{Causality, NotIntroduced};
use trail_payload::{
    Assignment, ConflictKind, Part, PartValue, Payload, Resolution, Resolve, Target,
    encode_concurrent_conflict, encode_resolve,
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
    #[error("No change comes before every side of `{part}` in item {entity}")]
    NoBase { entity: EntityId, part: Part },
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

impl Setting<'_> {
    fn assignment(&self) -> Assignment {
        let (_, payload) = self.entry.understood().expect("a setting is understood");
        payload
            .assignment()
            .expect("a head that differs from the base isn't the create")
    }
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
    let on: Vec<Setting> = merged
        .entries()
        .iter()
        .filter_map(|entry| {
            let value = entry.understood()?.1.value_for(part)?;
            Some(Setting { entry, value })
        })
        .collect();
    let heads = heads(&on, causality)?;
    let parents: Vec<&Entry> = heads.iter().map(|head| head.entry).collect();
    let ids: Vec<OpId> = parents.iter().map(|entry| entry.record().id()).collect();
    let target = Target {
        entity: merged.entity(),
        part: part.clone(),
    };
    let mut appended = Vec::new();
    let mut value = None;
    if heads.len() >= 2 {
        let base = base(&on, &heads, causality)?.ok_or_else(|| Error::NoBase {
            entity: target.entity,
            part: part.clone(),
        })?;
        match sides(&heads, base).as_slice() {
            [side] if projection.value_for(part).as_ref() != Some(&side.value) => {
                value = Some(side.assignment());
            }
            [_, _, ..] => {
                let payload = encode_concurrent_conflict(&target, &ids, base.entry.record().id())?;
                appended.extend(merge_made(
                    merged,
                    OpKind::Conflict,
                    payload,
                    &parents,
                    &[],
                )?);
            }
            _ => {}
        }
    }
    let stale = stale(merged, projection, &target, &heads, causality)?;
    if value.is_some() || !stale.is_empty() {
        let resolution = match value {
            Some(assignment) => Resolution::Sets {
                entity: target.entity,
                assignment,
            },
            None => Resolution::Closes(vec![target]),
        };
        let payload = encode_resolve(&Resolve {
            parents: ids,
            resolution,
        })?;
        appended.extend(merge_made(
            merged,
            OpKind::Resolve,
            payload,
            &parents,
            &stale,
        )?);
    }
    Ok(appended)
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

/// The open concurrent conflicts on `target` that a newer write superseded:
/// one of their parents causally precedes a head that isn't a parent.
fn stale<'log>(
    merged: &'log Log,
    projection: &Projection,
    target: &Target,
    heads: &[&Setting],
    causality: &impl Causality,
) -> Result<Vec<&'log Entry>, Error> {
    let entry = |id: OpId| {
        merged
            .entries()
            .iter()
            .find(|entry| entry.record().id() == id)
            .expect("a log holds what its conflicts name")
    };
    let mut stale = Vec::new();
    'conflicts: for open in &projection.open_conflicts {
        let conflict = &open.conflict;
        let concurrent = matches!(conflict.kind, ConflictKind::Concurrent { .. });
        if !concurrent || conflict.targets != std::slice::from_ref(target) {
            continue;
        }
        for &parent in &conflict.parents {
            for head in heads {
                if !conflict.parents.contains(&head.entry.record().id())
                    && causality.precedes(entry(parent).record(), head.entry.record())?
                {
                    stale.push(entry(open.id));
                    continue 'conflicts;
                }
            }
        }
    }
    Ok(stale)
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
    let named = || parents.iter().chain(resolved);
    let lamport = named().map(|entry| entry.record().lamport()).max();
    let ts = named()
        .map(|entry| {
            entry
                .understood()
                .expect("a merge judges what it understands")
                .0
                .ts
        })
        .max();
    let resolves: BTreeSet<OpId> = resolved.iter().map(|entry| entry.record().id()).collect();
    let record = Operation {
        entity_type: EntityType::from_name(merged.entity_type().as_str())
            .expect("a log that can be merged has a known type"),
        kind,
        entity: Some(merged.entity()),
        lamport: lamport.expect("a merge-made operation names others") + 1,
        resolves: resolves.into_iter().collect(),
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
