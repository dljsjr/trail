use std::borrow::Cow;

use crate::lines::{Line, Lines};

pub(crate) fn write(body: &str) -> String {
    if body.is_empty() {
        String::new()
    } else {
        format!("{body}\n")
    }
}

pub(crate) fn read<'a>(lines: impl IntoIterator<Item = Line<'a>>) -> String {
    let mut lines = lines.into_iter();
    let Some(first) = lines.next() else {
        return String::new();
    };
    let mut body = first.text.to_owned();
    for line in lines {
        body.push('\n');
        body.push_str(line.text);
    }
    body
}

/// The value the Markdown reader sees when Trail writes this body or block side.
pub fn written_body(body: &str) -> Cow<'_, str> {
    if body.contains('\r') {
        Cow::Owned(read(Lines::new(&write(body))))
    } else {
        Cow::Borrowed(body)
    }
}
