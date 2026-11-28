use crate::depth::enter;
use crate::{Error, Number, Object, Value};

/// The canonical bytes of `value`: its RFC 8785 serialization in UTF-8. Fails
/// when `value` nests deeper than [`MAX_DEPTH`].
pub fn canonicalize(value: &Value) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    write_value(&mut out, value, 0)?;
    Ok(out)
}

/// The canonical bytes of `object`, without cloning it into a [`Value`].
pub fn canonicalize_object(object: &Object) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    write_object(&mut out, object, 0)?;
    Ok(out)
}

/// `depth` is the number of containers around `value`.
fn write_value(out: &mut Vec<u8>, value: &Value, depth: usize) -> Result<(), Error> {
    match value {
        Value::Null => out.extend_from_slice(b"null"),
        Value::Bool(true) => out.extend_from_slice(b"true"),
        Value::Bool(false) => out.extend_from_slice(b"false"),
        Value::Number(number) => write_number(out, *number),
        Value::String(text) => write_string(out, text),
        Value::Array(items) => {
            let depth = enter(depth)?;
            out.push(b'[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(b',');
                }
                write_value(out, item, depth)?;
            }
            out.push(b']');
        }
        Value::Object(object) => write_object(out, object, depth)?,
    }
    Ok(())
}

fn write_object(out: &mut Vec<u8>, object: &Object, depth: usize) -> Result<(), Error> {
    let depth = enter(depth)?;
    out.push(b'{');
    for (index, (name, member)) in object.iter().enumerate() {
        if index > 0 {
            out.push(b',');
        }
        write_string(out, name);
        out.push(b':');
        write_value(out, member, depth)?;
    }
    out.push(b'}');
    Ok(())
}

fn write_number(out: &mut Vec<u8>, number: Number) {
    out.extend_from_slice(
        ryu_js::Buffer::new()
            .format_finite(number.as_f64())
            .as_bytes(),
    );
}

fn write_string(out: &mut Vec<u8>, text: &str) {
    out.push(b'"');
    for c in text.chars() {
        match c {
            '"' => out.extend_from_slice(b"\\\""),
            '\\' => out.extend_from_slice(b"\\\\"),
            '\u{8}' => out.extend_from_slice(b"\\b"),
            '\u{c}' => out.extend_from_slice(b"\\f"),
            '\n' => out.extend_from_slice(b"\\n"),
            '\r' => out.extend_from_slice(b"\\r"),
            '\t' => out.extend_from_slice(b"\\t"),
            '\u{0}'..='\u{1f}' => {
                out.extend_from_slice(format!("\\u{:04x}", u32::from(c)).as_bytes())
            }
            c => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    out.push(b'"');
}
