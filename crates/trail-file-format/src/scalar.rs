use trail_jcs::Value;

/// The text that reads back as `value` (storage spec 13.4).
pub(crate) fn write_value(value: &Value) -> Result<String, trail_jcs::Error> {
    match value {
        Value::String(text) => write_string(text),
        other => json(other),
    }
}

/// A string is plain when it starts with an ASCII letter or digit, holds only
/// ASCII letters, digits, spaces, and `_.,/()+-:@`, does not end with a space
/// or `:`, holds no `: `, and could not be read as another kind of value.
/// Every other string is a JSON string.
pub(crate) fn write_string(text: &str) -> Result<String, trail_jcs::Error> {
    if is_plain(text) {
        return Ok(text.to_owned());
    }
    json(&Value::String(text.to_owned()))
}

/// Canonical JSON, with the characters escaped that YAML doesn't allow in a
/// file and JSON leaves as they are.
fn json(value: &Value) -> Result<String, trail_jcs::Error> {
    let bytes = trail_jcs::canonicalize(value)?;
    let mut text = String::new();
    // Canonical JSON is UTF-8, and has these characters only inside strings.
    for character in String::from_utf8_lossy(&bytes).chars() {
        match character {
            '\u{7f}'..='\u{9f}' | '\u{fffe}' | '\u{ffff}' => {
                text.push_str(&format!("\\u{:04x}", u32::from(character)));
            }
            other => text.push(other),
        }
    }
    Ok(text)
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

/// Whether the YAML reader takes plain `text` for something other than text.
/// It reads binary numbers too, which YAML 1.2 doesn't have (SDD 4.6).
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
    if let Some(digits) = text.strip_prefix("0b") {
        return all(digits, 2);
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
