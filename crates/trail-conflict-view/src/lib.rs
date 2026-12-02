//! Open conflicts as seen in a log (storage spec 4.8, 12.5, 13.5).

use std::collections::{BTreeMap, BTreeSet};

use trail_id::{EntityId, OpId};
use trail_log::Log;
use trail_name::TypeName;
use trail_payload::{ConflictKind, Target};
use trail_projection::OpenConflict;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConflictView {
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
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {}

pub fn conflicts(
    _log: &Log,
    open: &[OpenConflict],
) -> Result<BTreeMap<EntityId, Vec<ConflictView>>, Error> {
    let mut views = BTreeMap::new();
    for conflict in open {
        let kind = match &conflict.conflict.kind {
            ConflictKind::Rule { rule } => NoteKind::Rule(rule.clone()),
            ConflictKind::Other { kind, .. } => NoteKind::Other(kind.clone()),
            ConflictKind::Concurrent { .. } => continue,
        };
        add_note(&mut views, conflict, kind);
    }
    Ok(views)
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
