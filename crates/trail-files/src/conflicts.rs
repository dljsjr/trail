use trail_commands::{ConflictView, FieldValue};
use trail_file_format::ConflictBlock;
use trail_jcs::Value;

pub(crate) fn conflict_block(conflict: &ConflictView) -> ConflictBlock {
    match conflict {
        ConflictView::Field { name, values } => {
            let show = |value: &Option<FieldValue>| {
                value.as_ref().map(|value| match value {
                    FieldValue::Value(value) => value.clone(),
                    FieldValue::Identity(label) => Value::String(label.full()),
                })
            };
            ConflictBlock::Field {
                name: name.clone(),
                base: show(&values.base),
                sides: values.sides.iter().map(show).collect(),
            }
        }
        ConflictView::Body(values) => ConflictBlock::Body {
            base: values.base.clone(),
            sides: values.sides.clone(),
        },
    }
}
