use trail_name::Name;
use trail_payload::RelationType;

use crate::{
    Entry, Error, Frontmatter, Page, ParsedBlock, ValueError, block,
    lines::{Line, Lines},
    scalar,
};

/// Reads a page. `relation_types` names the keys whose values are lists of
/// task references.
pub fn parse(text: &str, relation_types: &[RelationType]) -> Result<Page, Error> {
    let mut lines = Lines::new(text);
    lines
        .next()
        .filter(|line| line.text == "---")
        .ok_or(Error::NoOpeningRule)?;
    let (frontmatter, blocks) = parse_frontmatter(&mut lines, relation_types)?;
    Ok(Page {
        frontmatter,
        body: parse_body(lines.remaining)?,
        blocks,
    })
}

fn parse_body(rest: &str) -> Result<String, Error> {
    if rest.is_empty() {
        return Ok(String::new());
    }
    let rest = rest.replace("\r\n", "\n");
    let body = rest.strip_prefix('\n').ok_or(Error::NoBlankLine)?;
    Ok(body.strip_suffix('\n').unwrap_or(body).to_owned())
}

fn parse_frontmatter(
    lines: &mut Lines<'_>,
    relation_types: &[RelationType],
) -> Result<(Frontmatter, Vec<ParsedBlock>), Error> {
    let mut entries: Vec<(Name, Entry)> = Vec::new();
    let mut blocks: Vec<ParsedBlock> = Vec::new();
    let mut list_is_open = false;
    while let Some(line) = lines.next() {
        if line.text == "---" {
            let keys = blocks.iter().flat_map(|block| block.label.keys());
            return Ok((Frontmatter::new(entries, keys)?, blocks));
        }
        let (text, line_number) = (line.text, line.number);
        if let Some(block) = block::read(line, lines) {
            blocks.push(block?);
            list_is_open = false;
            continue;
        }
        let trimmed = text.trim();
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
        let (key, value) = key_value(line)?;
        let name = key.as_str();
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
    Err(Error::NoClosingRule)
}

pub(crate) fn key_value(line: Line<'_>) -> Result<(Name, &str), Error> {
    let (name, value) = line
        .text
        .split_once(':')
        .filter(|(_, value)| value.is_empty() || value.starts_with(' '))
        .ok_or(Error::InvalidLine { line: line.number })?;
    let key = name
        .parse()
        .map_err(|_| Error::InvalidKey(name.to_owned()))?;
    Ok((key, value))
}

pub(crate) fn invalid_value(line: usize, key: &str) -> impl FnOnce(ValueError) -> Error {
    let key = key.to_owned();
    move |source| Error::InvalidValue { line, key, source }
}
