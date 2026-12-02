//! Open conflicts as seen in a log (storage spec 4.8, 12.5, 13.5).

use std::collections::{BTreeMap, BTreeSet, btree_map};

use trail_id::{EntityId, OpId};
use trail_jcs::{Value, canonicalize};
use trail_log::{Entry, Log};
use trail_name::TypeName;
use trail_payload::{ConflictKind, Part, PartValue, Target};
use trail_projection::OpenConflict;

#[derive(Debug, Clone, PartialEq)]
pub enum ConflictView {
    Concurrent {
        part: Part,
        ids: Vec<OpId>,
        base: PartValue,
        sides: Vec<PartValue>,
    },
    Note(Note),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub id: OpId,
    pub kind: NoteKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteKind {
    Rule(String),
    Other(TypeName),
    Concurrent,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("Trail data is damaged: conflict {conflict} has fewer than two sides for `{part}`")]
    TooFewSides { conflict: OpId, part: Part },
    #[error("Trail data is damaged: change {change} in conflict {conflict} doesn't set `{part}`")]
    NoPartValue {
        conflict: OpId,
        change: OpId,
        part: Part,
    },
}

/// The conflicts of the projection of `log`, grouped by the entities they target.
pub fn conflicts(
    log: &Log,
    open: &[OpenConflict],
) -> Result<BTreeMap<EntityId, Vec<ConflictView>>, Error> {
    let mut views = BTreeMap::new();
    let mut groups: BTreeMap<Part, Group> = BTreeMap::new();
    let mut by_id: Option<BTreeMap<OpId, &Entry>> = None;
    for conflict in open {
        let kind = match &conflict.conflict.kind {
            ConflictKind::Rule { rule } => NoteKind::Rule(rule.clone()),
            ConflictKind::Other { kind, .. } => NoteKind::Other(kind.clone()),
            ConflictKind::Concurrent { base } => {
                let part = &conflict.conflict.targets[0].part;
                if matches!(part, Part::Relation(_)) {
                    add_note(&mut views, conflict, NoteKind::Concurrent);
                    continue;
                }
                let entries = by_id.get_or_insert_with(|| {
                    log.entries()
                        .iter()
                        .map(|entry| (entry.record().id(), entry))
                        .collect()
                });
                let Some(observation) = Group::observe(entries, conflict, *base, part)? else {
                    add_note(&mut views, conflict, NoteKind::Concurrent);
                    continue;
                };
                match groups.entry(part.clone()) {
                    btree_map::Entry::Vacant(slot) => {
                        slot.insert(observation);
                    }
                    btree_map::Entry::Occupied(mut slot) => slot.get_mut().merge(observation),
                }
                continue;
            }
        };
        add_note(&mut views, conflict, kind);
    }
    if !groups.is_empty() {
        views
            .entry(log.entity())
            .or_default()
            .extend(
                groups
                    .into_iter()
                    .map(|(part, group)| ConflictView::Concurrent {
                        part,
                        ids: group.ids.into_iter().collect(),
                        base: group.base,
                        sides: group.sides.into_values().collect(),
                    }),
            );
    }
    Ok(views)
}

struct Group {
    ids: BTreeSet<OpId>,
    base_rank: (u64, OpId),
    base: PartValue,
    sides: BTreeMap<Vec<u8>, PartValue>,
}

impl Group {
    fn observe(
        entries: &BTreeMap<OpId, &Entry>,
        conflict: &OpenConflict,
        base: OpId,
        part: &Part,
    ) -> Result<Option<Self>, Error> {
        let base_entry = entries[&base];
        let Some(base_value) = named_value(base_entry, conflict.id, part)? else {
            return Ok(None);
        };
        let base_bytes = bytes(&base_value);
        let mut sides = BTreeMap::new();
        for id in &conflict.conflict.parents {
            let Some(value) = named_value(entries[id], conflict.id, part)? else {
                return Ok(None);
            };
            let bytes = bytes(&value);
            if bytes != base_bytes {
                sides.insert(bytes, value);
            }
        }
        if sides.len() < 2 {
            return Err(Error::TooFewSides {
                conflict: conflict.id,
                part: part.clone(),
            });
        }
        Ok(Some(Self {
            ids: BTreeSet::from([conflict.id]),
            base_rank: (base_entry.record().lamport(), base),
            base: base_value,
            sides,
        }))
    }

    fn merge(&mut self, other: Self) {
        if other.base_rank > self.base_rank {
            self.base_rank = other.base_rank;
            self.base = other.base;
        }
        self.ids.extend(other.ids);
        self.sides.extend(other.sides);
    }
}

fn named_value(entry: &Entry, conflict: OpId, part: &Part) -> Result<Option<PartValue>, Error> {
    entry
        .understood()
        .map(|(_, payload)| {
            payload.value_for(part).ok_or_else(|| Error::NoPartValue {
                conflict,
                change: entry.record().id(),
                part: part.clone(),
            })
        })
        .transpose()
}

fn bytes(value: &PartValue) -> Vec<u8> {
    canonicalize(&Value::from(value.clone())).expect("a decoded part value fits in an operation")
}

fn add_note(
    views: &mut BTreeMap<EntityId, Vec<ConflictView>>,
    conflict: &OpenConflict,
    kind: NoteKind,
) {
    let note = ConflictView::Note(Note {
        id: conflict.id,
        kind,
    });
    let entities: BTreeSet<_> = conflict
        .conflict
        .targets
        .iter()
        .map(|Target { entity, .. }| *entity)
        .collect();
    for entity in entities {
        views.entry(entity).or_default().push(note.clone());
    }
}
