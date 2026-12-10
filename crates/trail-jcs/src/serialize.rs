use crate::depth::enter;
use crate::{Error, Number, Object, Value};

/// The canonical bytes of `value`: its RFC 8785 serialization in UTF-8. Fails
/// when `value` nests deeper than [`MAX_DEPTH`].
pub fn canonicalize(value: &Value) -> Result<Vec<u8>, Error> {
    canonical_text(value).map(String::into_bytes)
}

/// The canonical serialization of `value` as text.
pub fn canonical_text(value: &Value) -> Result<String, Error> {
    check_depth(value, 0)?;
    Ok(serialized(value))
}

fn serialized(value: &Value) -> String {
    let mut out = String::new();
    write_value(&mut out, value);
    out
}

/// The canonical serialization of a string.
pub fn canonical_string(text: &str) -> String {
    let mut out = String::new();
    write_string(&mut out, text);
    out
}

/// The canonical bytes of `object`, without cloning it into a [`Value`].
pub fn canonicalize_object(object: &Object) -> Result<Vec<u8>, Error> {
    object.check_depth()?;
    let mut out = String::new();
    write_object(&mut out, object);
    Ok(out.into_bytes())
}

impl Object {
    /// Checks the nesting of a constructed object without writing its JSON.
    pub fn check_depth(&self) -> Result<(), Error> {
        let depth = enter(0)?;
        self.iter()
            .try_for_each(|(_, value)| check_depth(value, depth))
    }
}

fn check_depth(value: &Value, depth: usize) -> Result<(), Error> {
    match value {
        Value::Array(items) => {
            let depth = enter(depth)?;
            items.iter().try_for_each(|item| check_depth(item, depth))
        }
        Value::Object(object) => {
            let depth = enter(depth)?;
            object
                .iter()
                .try_for_each(|(_, member)| check_depth(member, depth))
        }
        _ => Ok(()),
    }
}

fn write_value(out: &mut String, value: &Value) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => write_number(out, *number),
        Value::String(text) => write_string(out, text),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_value(out, item);
            }
            out.push(']');
        }
        Value::Object(object) => write_object(out, object),
    }
}

fn write_object(out: &mut String, object: &Object) {
    out.push('{');
    for (index, (name, member)) in object.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        write_string(out, name);
        out.push(':');
        write_value(out, member);
    }
    out.push('}');
}

fn write_number(out: &mut String, number: Number) {
    out.push_str(number_text(&mut ryu_js::Buffer::new(), number));
}

pub(crate) fn number_text(buffer: &mut ryu_js::Buffer, number: Number) -> &str {
    buffer.format_finite(number.as_f64())
}

fn write_string(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        if let Some(escape) = string_escape(ch) {
            out.push_str(escape);
        } else {
            out.push(ch);
        }
    }
    out.push('"');
}

pub(crate) fn string_escape(ch: char) -> Option<&'static str> {
    const CONTROL: [&str; 32] = [
        r"\u0000", r"\u0001", r"\u0002", r"\u0003", r"\u0004", r"\u0005", r"\u0006", r"\u0007",
        r"\b", r"\t", r"\n", r"\u000b", r"\f", r"\r", r"\u000e", r"\u000f", r"\u0010", r"\u0011",
        r"\u0012", r"\u0013", r"\u0014", r"\u0015", r"\u0016", r"\u0017", r"\u0018", r"\u0019",
        r"\u001a", r"\u001b", r"\u001c", r"\u001d", r"\u001e", r"\u001f",
    ];
    match ch {
        '"' => Some("\\\""),
        '\\' => Some("\\\\"),
        _ => CONTROL.get(ch as usize).copied(),
    }
}
