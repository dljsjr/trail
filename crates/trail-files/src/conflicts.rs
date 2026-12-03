use trail_commands::{ConflictNoteKind, ConflictView, FieldValue, PlacementView};
use trail_file_format::{ConflictBlock, FilePlacement, NoteLabel};
use trail_jcs::Value;

pub(crate) fn conflict_block(conflict: &ConflictView) -> ConflictBlock {
    match conflict {
        ConflictView::Field { name, values } => {
            let show = |value: &FieldValue| match value {
                FieldValue::Value(value) => value.clone(),
                FieldValue::Identity(label) => Value::String(label.full()),
            };
            ConflictBlock::Field {
                name: name.clone(),
                base: show(&values.base),
                sides: values.sides.iter().map(show).collect(),
            }
        }
        ConflictView::Placement(values) => {
            let show = |value: &PlacementView| FilePlacement {
                project: value.project.full(),
                kind: value.kind.clone(),
                parent: value.parent.as_ref().map(|parent| parent.full()),
            };
            ConflictBlock::Placement {
                base: show(&values.base),
                sides: values.sides.iter().map(show).collect(),
            }
        }
        ConflictView::Body(values) => ConflictBlock::Body {
            base: values.base.clone(),
            sides: values.sides.clone(),
        },
        ConflictView::Note(note) => {
            let id = note.id;
            let (label, text) = match &note.kind {
                ConflictNoteKind::Rule(name) => (
                    NoteLabel::Rule {
                        name: name.clone(),
                        id,
                    },
                    "These changes disagree about a rule.",
                ),
                ConflictNoteKind::Other(kind) => (
                    NoteLabel::Kind {
                        kind: kind.clone(),
                        id,
                    },
                    "This version of Trail doesn't show the details of this conflict.",
                ),
                ConflictNoteKind::Concurrent => (
                    NoteLabel::Kind {
                        kind: "concurrent".parse().expect("a conflict kind"),
                        id,
                    },
                    "Trail can't show the values in this conflict.",
                ),
            };
            ConflictBlock::Note {
                label,
                text: text.to_owned(),
            }
        }
    }
}
