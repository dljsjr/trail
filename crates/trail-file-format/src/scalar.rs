use trail_jcs::Value;

use crate::error::ValueError;

/// Reads the text after `key:` as a value (storage spec 13.4). The text
/// starts with a space, or is empty.
pub(crate) fn value(text: &str) -> Result<Value, ValueError> {
    match text.trim_start().chars().next() {
        Some('[' | '{') => trail_jcs::parse(text.trim().as_bytes()).map_err(ValueError::Json),
        Some('"' | '\'') => quoted(text).map(Value::String),
        _ => plain(text),
    }
}

fn quoted(text: &str) -> Result<String, ValueError> {
    let (string, rest) = quoted_literal(text.trim_start())?;
    end_of_scalar(rest)?;
    Ok(string)
}

fn quoted_literal(text: &str) -> Result<(String, &str), ValueError> {
    if text.starts_with('"') {
        double_quoted(text)
    } else {
        single_quoted(text)
    }
}

fn end_of_scalar(rest: &str) -> Result<(), ValueError> {
    let is_comment = rest.starts_with([' ', '\t']) && rest.trim_start().starts_with('#');
    if rest.trim().is_empty() || is_comment {
        Ok(())
    } else {
        Err(ValueError::TextAfterValue)
    }
}

fn double_quoted(text: &str) -> Result<(String, &str), ValueError> {
    let mut escaped = false;
    for (index, c) in text.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => {
                let (literal, rest) = text.split_at(index + 1);
                let Value::String(string) =
                    trail_jcs::parse(literal.as_bytes()).map_err(ValueError::Json)?
                else {
                    unreachable!("a double-quoted literal parses to a string")
                };
                return Ok((string, rest));
            }
            _ => {}
        }
    }
    Err(ValueError::UnterminatedString)
}

fn single_quoted(text: &str) -> Result<(String, &str), ValueError> {
    let mut string = String::new();
    let mut chars = text.char_indices().skip(1).peekable();
    while let Some((index, c)) = chars.next() {
        match c {
            '\'' if chars.next_if(|(_, next)| *next == '\'').is_some() => string.push('\''),
            '\'' => return Ok((string, &text[index + 1..])),
            c => string.push(c),
        }
    }
    Err(ValueError::UnterminatedString)
}

/// How the value of a relation type's key goes on after `key:`.
pub(crate) enum List {
    /// The items follow on the next lines.
    Block,
    Flow(Vec<String>),
}

pub(crate) fn list(text: &str) -> Result<List, ValueError> {
    let text = text.trim_start();
    if text.is_empty() || text.starts_with('#') {
        return Ok(List::Block);
    }
    let Some(mut rest) = text.strip_prefix('[') else {
        return Err(ValueError::NotAList);
    };
    let mut items = Vec::new();
    rest = rest.trim_start();
    if let Some(after) = rest.strip_prefix(']') {
        end_of_scalar(after)?;
        return Ok(List::Flow(items));
    }
    loop {
        let (item, after) = flow_item(rest.trim_start())?;
        items.push(item);
        rest = after.trim_start();
        if let Some(after) = rest.strip_prefix(',') {
            rest = after;
        } else if let Some(after) = rest.strip_prefix(']') {
            end_of_scalar(after)?;
            return Ok(List::Flow(items));
        } else {
            return Err(ValueError::UnterminatedList);
        }
    }
}

fn flow_item(text: &str) -> Result<(String, &str), ValueError> {
    if text.starts_with(['"', '\'']) {
        return quoted_literal(text);
    }
    let end = text.find([',', ']']).ok_or(ValueError::UnterminatedList)?;
    let item = text[..end].trim();
    if item.is_empty() {
        return Err(ValueError::Empty);
    }
    Ok((item.to_owned(), &text[end..]))
}

/// Reads the text after `- ` in a block list.
pub(crate) fn block_item(text: &str) -> Result<String, ValueError> {
    if text.starts_with(['"', '\'']) {
        return quoted(text);
    }
    plain_text(text).map(str::to_owned)
}

fn plain_text(text: &str) -> Result<&str, ValueError> {
    let end = text.find(" #").unwrap_or(text.len());
    let text = text[..end].trim();
    if text.is_empty() {
        Err(ValueError::Empty)
    } else {
        Ok(text)
    }
}

fn plain(text: &str) -> Result<Value, ValueError> {
    let text = plain_text(text)?;
    if is_json_number(text) || matches!(text, "true" | "false" | "null") {
        trail_jcs::parse(text.as_bytes()).map_err(ValueError::Json)
    } else {
        Ok(Value::String(text.to_owned()))
    }
}

fn is_json_number(text: &str) -> bool {
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let rest = text.strip_prefix('-').unwrap_or(text);
    let integer = digits(rest);
    if integer == 0 || (integer > 1 && rest.starts_with('0')) {
        return false;
    }
    let mut rest = &rest[integer..];
    if let Some(fraction) = rest.strip_prefix('.') {
        let count = digits(fraction);
        if count == 0 {
            return false;
        }
        rest = &fraction[count..];
    }
    if let Some(exponent) = rest.strip_prefix(['e', 'E']) {
        let exponent = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
        let count = digits(exponent);
        return count > 0 && count == exponent.len();
    }
    rest.is_empty()
}

/// The text that reads back as `value` (storage spec 13.4).
pub(crate) fn write_value(value: &Value) -> Result<String, trail_jcs::Error> {
    match value {
        Value::String(text) => Ok(write_string(text)),
        other => {
            let bytes = trail_jcs::canonicalize(other)?;
            Ok(String::from_utf8(bytes).expect("canonical JSON is UTF-8"))
        }
    }
}

/// A string is plain when it starts with an ASCII letter or digit, holds only
/// ASCII letters, digits, spaces, and `_.,/()+-:@`, does not end with a space
/// or `:`, holds no `: `, and could not be read as another kind of value.
/// Every other string is a JSON string.
pub(crate) fn write_string(text: &str) -> String {
    if is_plain(text) {
        return text.to_owned();
    }
    json_string(text)
}

pub(crate) fn json_string(text: &str) -> String {
    let bytes =
        trail_jcs::canonicalize(&Value::String(text.to_owned())).expect("a string is not nested");
    String::from_utf8(bytes).expect("canonical JSON is UTF-8")
}

fn is_plain(text: &str) -> bool {
    let starts_well = text.starts_with(|c: char| c.is_ascii_alphanumeric());
    let allowed = text
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || " _.,/()+-:@".contains(c));
    starts_well
        && allowed
        && !text.ends_with([' ', ':'])
        && !text.contains(": ")
        && !is_keyword_or_number(text)
}

/// A YAML 1.2 reader takes more plain text for a number than JSON does, so
/// this is wider than [`is_json_number`].
fn is_keyword_or_number(text: &str) -> bool {
    let all = |digits: &str, radix| !digits.is_empty() && digits.chars().all(|c| c.is_digit(radix));
    if text.eq_ignore_ascii_case("true")
        || text.eq_ignore_ascii_case("false")
        || text.eq_ignore_ascii_case("null")
    {
        return true;
    }
    if let Some(digits) = text.strip_prefix("0x") {
        return all(digits, 16);
    }
    if let Some(digits) = text.strip_prefix("0o") {
        return all(digits, 8);
    }
    let (mantissa, exponent) = match text.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (text, None),
    };
    let (integer, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let exponent_digits = exponent.map(|e| e.strip_prefix(['+', '-']).unwrap_or(e));
    all(integer, 10)
        && fraction.chars().all(|c| c.is_ascii_digit())
        && exponent_digits.is_none_or(|digits| all(digits, 10))
}
