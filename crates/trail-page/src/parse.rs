use trail_name::Name;
use trail_payload::RelationType;

use crate::{Entry, Error, Frontmatter, Page, ValueError, scalar};

/// Reads a page. `relation_types` names the keys whose values are lists of
/// task references.
pub fn parse(text: &str, relation_types: &[RelationType]) -> Result<Page, Error> {
    let text = text.replace("\r\n", "\n");
    let after_opening = text.strip_prefix("---\n").ok_or(Error::NoOpeningRule)?;
    let (front, rest) = split_at_closing_rule(after_opening)?;
    Ok(Page {
        frontmatter: parse_frontmatter(front, relation_types)?,
        body: parse_body(rest)?,
    })
}

fn split_at_closing_rule(after_opening: &str) -> Result<(&str, &str), Error> {
    let mut offset = 0;
    for line in after_opening.split_inclusive('\n') {
        if line.trim_end_matches('\n') == "---" {
            return Ok((
                &after_opening[..offset],
                &after_opening[offset + line.len()..],
            ));
        }
        offset += line.len();
    }
    Err(Error::NoClosingRule)
}

fn parse_body(rest: &str) -> Result<String, Error> {
    if rest.is_empty() {
        return Ok(String::new());
    }
    let body = rest.strip_prefix('\n').ok_or(Error::NoBlankLine)?;
    Ok(body.strip_suffix('\n').unwrap_or(body).to_owned())
}

fn parse_frontmatter(front: &str, relation_types: &[RelationType]) -> Result<Frontmatter, Error> {
    let mut entries: Vec<(Name, Entry)> = Vec::new();
    let mut list_is_open = false;
    for (index, line) in front.lines().enumerate() {
        let line_number = index + 2;
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(item) = trimmed.strip_prefix("- ") {
            let Some((key, Entry::List(items))) = entries.last_mut().filter(|_| list_is_open)
            else {
                return Err(Error::ItemOutsideList { line: line_number });
            };
            let item =
                scalar::block_item(item).map_err(invalid_value(line_number, key.as_str()))?;
            items.push(item);
            continue;
        }
        let (name, value) = line
            .split_once(':')
            .filter(|(_, value)| value.is_empty() || value.starts_with(' '))
            .ok_or(Error::InvalidLine { line: line_number })?;
        let key: Name = name
            .parse()
            .map_err(|_| Error::InvalidKey(name.to_owned()))?;
        let invalid_value = invalid_value(line_number, name);
        let entry = if relation_types
            .iter()
            .any(|relation| relation.as_str() == name)
        {
            match scalar::list(value).map_err(invalid_value)? {
                scalar::List::Block => {
                    list_is_open = true;
                    Entry::List(Vec::new())
                }
                scalar::List::Flow(items) => {
                    list_is_open = false;
                    Entry::List(items)
                }
            }
        } else {
            list_is_open = false;
            Entry::Value(scalar::value(value).map_err(invalid_value)?)
        };
        entries.push((key, entry));
    }
    Frontmatter::new(entries)
}

fn invalid_value(line: usize, key: &str) -> impl FnOnce(ValueError) -> Error {
    let key = key.to_owned();
    move |source| Error::InvalidValue { line, key, source }
}
