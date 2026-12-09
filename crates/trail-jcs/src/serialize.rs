use std::convert::Infallible;

use crate::depth::enter;
use crate::{Error, Number, Object, Value, parse};

/// Parses `input` like [`parse`] and requires it to be the canonical
/// serialization of the value it holds.
pub fn parse_canonical(input: &[u8]) -> Result<Value, Error> {
    let value = parse(input)?;
    let mut out = String::new();
    // The parser has already checked the depth of every container.
    let Ok(()) = write_value(&mut out, &value, ());
    if out.as_bytes() != input {
        return Err(Error::NotCanonical);
    }
    Ok(value)
}

trait Nesting: Copy {
    type Error;

    fn deeper(self) -> Result<Self, Self::Error>;
}

#[derive(Clone, Copy)]
struct CountDepth(usize);

impl Nesting for CountDepth {
    type Error = Error;

    fn deeper(self) -> Result<Self, Error> {
        enter(self.0).map(Self)
    }
}

impl Nesting for () {
    type Error = Infallible;

    fn deeper(self) -> Result<Self, Infallible> {
        Ok(())
    }
}

/// The canonical bytes of `value`: its RFC 8785 serialization in UTF-8. Fails
/// when `value` nests deeper than [`MAX_DEPTH`].
pub fn canonicalize(value: &Value) -> Result<Vec<u8>, Error> {
    canonical_text(value).map(String::into_bytes)
}

/// The canonical serialization of `value` as text.
pub fn canonical_text(value: &Value) -> Result<String, Error> {
    let mut out = String::new();
    write_value(&mut out, value, CountDepth(0))?;
    Ok(out)
}

/// The canonical serialization of a string.
pub fn canonical_string(text: &str) -> String {
    let mut out = String::new();
    write_string(&mut out, text);
    out
}

/// The canonical bytes of `object`, without cloning it into a [`Value`].
pub fn canonicalize_object(object: &Object) -> Result<Vec<u8>, Error> {
    let mut out = String::new();
    write_object(&mut out, object, CountDepth(0))?;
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

fn write_value<D: Nesting>(out: &mut String, value: &Value, depth: D) -> Result<(), D::Error> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => write_number(out, *number),
        Value::String(text) => write_string(out, text),
        Value::Array(items) => {
            let depth = depth.deeper()?;
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_value(out, item, depth)?;
            }
            out.push(']');
        }
        Value::Object(object) => write_object(out, object, depth)?,
    }
    Ok(())
}

fn write_object<D: Nesting>(out: &mut String, object: &Object, depth: D) -> Result<(), D::Error> {
    let depth = depth.deeper()?;
    out.push('{');
    for (index, (name, member)) in object.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        write_string(out, name);
        out.push(':');
        write_value(out, member, depth)?;
    }
    out.push('}');
    Ok(())
}

fn write_number(out: &mut String, number: Number) {
    out.push_str(ryu_js::Buffer::new().format_finite(number.as_f64()));
}

fn write_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{0}'..='\u{1f}' => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
}
