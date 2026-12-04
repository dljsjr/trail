use trail_name_grammar::Name;
use trail_op::EntityType;
use trail_payload::RelationType;
use trail_schema::fields;

use crate::{
    BlockPart, Entry, Error, Frontmatter, ParsedBlock, ParsedFile, ValueError, block,
    lines::{Line, Lines},
    model::Slot,
    scalar,
};

/// Reads a task file. `relation_types` are the keys that hold lists of task references.
/// Read body conflict markers only if the body was in conflict when written.
pub fn parse_task(
    text: &str,
    relation_types: &[RelationType],
    body_in_conflict: bool,
) -> Result<ParsedFile, Error> {
    parse(text, EntityType::Task, relation_types, body_in_conflict)
}

/// Reads a project file. Read body conflict markers only if the body was in conflict when written.
pub fn parse_project(text: &str, body_in_conflict: bool) -> Result<ParsedFile, Error> {
    parse(text, EntityType::Project, &[], body_in_conflict)
}

fn parse(
    text: &str,
    ty: EntityType,
    relation_types: &[RelationType],
    body_in_conflict: bool,
) -> Result<ParsedFile, Error> {
    let mut lines = Lines::new(text);
    lines
        .next()
        .filter(|line| line.text == "---")
        .ok_or(Error::NoOpeningRule)?;
    let (frontmatter, mut blocks) = parse_frontmatter(&mut lines, ty, relation_types)?;
    let body = parse_body(lines, body_in_conflict, &mut blocks)?;
    Ok(ParsedFile {
        frontmatter,
        body,
        blocks,
    })
}

fn parse_body(
    mut lines: Lines<'_>,
    body_in_conflict: bool,
    blocks: &mut Vec<ParsedBlock>,
) -> Result<String, Error> {
    if lines.remaining.is_empty() {
        return Ok(String::new());
    }
    let blank = lines
        .next()
        .filter(|line| line.text.is_empty())
        .ok_or(Error::NoBlankLine)?;
    let raw = lines.remaining;
    if body_in_conflict
        && let Some(first) = lines
            .by_ref()
            .find(|line| block::looks_like_boundary(line.text))
    {
        let misplaced = || Error::MisplacedConflict { line: first.number };
        if first.number != blank.number + 1 {
            return Err(misplaced());
        }
        let block = block::read(first, &mut lines)
            .ok_or(Error::MalformedConflict { line: first.number })??;
        if block.part != BlockPart::Body || !lines.remaining.is_empty() {
            return Err(misplaced());
        }
        blocks.push(block);
        return Ok(String::new());
    }
    let body = raw.replace("\r\n", "\n");
    Ok(body.strip_suffix('\n').unwrap_or(&body).to_owned())
}

fn parse_frontmatter(
    lines: &mut Lines<'_>,
    ty: EntityType,
    relation_types: &[RelationType],
) -> Result<(Frontmatter, Vec<ParsedBlock>), Error> {
    let mut entries: Vec<(Name, Entry)> = Vec::new();
    let mut blocks: Vec<ParsedBlock> = Vec::new();
    let mut list_is_open = false;
    while let Some(line) = lines.next() {
        if line.text == "---" {
            let keys = blocks.iter().filter_map(|block| match &block.part {
                BlockPart::Field(name) => Some(name.as_str()),
                BlockPart::Body => None,
            });
            return Ok((Frontmatter::new(entries, keys)?, blocks));
        }
        let (text, line_number) = (line.text, line.number);
        if let Some(block) = block::read(line, lines) {
            let block = block?;
            match &block.part {
                BlockPart::Body => return Err(Error::MisplacedConflict { line: line.number }),
                BlockPart::Field(name) if !fields::is_known(ty, name.as_str()) => {
                    return Err(Error::UnknownKey(name.as_str().to_owned()));
                }
                BlockPart::Field(_) => {}
            }
            blocks.push(block);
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
        let relation = relation_types
            .iter()
            .any(|relation| relation.as_str() == name);
        let entry = match Slot::of(name, ty == EntityType::Task, relation) {
            Slot::Relation(_) => match scalar::list(value).map_err(invalid_value)? {
                scalar::List::Block => {
                    list_is_open = true;
                    Entry::List(Vec::new())
                }
                scalar::List::Flow(items) => {
                    list_is_open = false;
                    Entry::List(items)
                }
            },
            Slot::Field(name) if !fields::is_known(ty, name) => {
                return Err(Error::UnknownKey(name.to_owned()));
            }
            _ => {
                list_is_open = false;
                Entry::Value(scalar::value(value).map_err(invalid_value)?)
            }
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
