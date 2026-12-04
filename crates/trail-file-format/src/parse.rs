use trail_jcs::Value;
use trail_name_grammar::Name;
use trail_op::EntityType;
use trail_payload::RelationType;
use trail_schema::fields;

use crate::{
    BlockPart, Entry, Error, Frontmatter, ParsedBlock, ParsedFile, ValueError, block,
    lines::{Line, Lines},
    model::Slot,
    yaml,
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

/// Reads the lines up to the closing `---`. A conflict block stands for a key,
/// so the lines between two blocks are a mapping of their own.
fn parse_frontmatter(
    lines: &mut Lines<'_>,
    ty: EntityType,
    relation_types: &[RelationType],
) -> Result<(Frontmatter, Vec<ParsedBlock>), Error> {
    let mut entries = Vec::new();
    let mut blocks: Vec<ParsedBlock> = Vec::new();
    let mut between = Vec::new();
    let mut read_between = |between: &mut Vec<Line<'_>>| -> Result<(), Error> {
        for found in yaml::read(between)? {
            entries.push(entry(ty, relation_types, found)?);
        }
        between.clear();
        Ok(())
    };
    while let Some(line) = lines.next() {
        if line.text == "---" {
            read_between(&mut between)?;
            let keys = blocks.iter().filter_map(|block| match &block.part {
                BlockPart::Field(name) => Some(name.as_str()),
                BlockPart::Body => None,
            });
            return Ok((Frontmatter::new(entries, keys)?, blocks));
        }
        let Some(block) = block::read(line, lines) else {
            between.push(line);
            continue;
        };
        let block = block?;
        match &block.part {
            BlockPart::Body => return Err(Error::MisplacedConflict { line: line.number }),
            BlockPart::Field(name) if !fields::is_known(ty, name.as_str()) => {
                return Err(Error::UnknownKey(name.as_str().to_owned()));
            }
            BlockPart::Field(_) => {}
        }
        read_between(&mut between)?;
        blocks.push(block);
    }
    Err(Error::NoClosingRule)
}

fn entry(
    ty: EntityType,
    relation_types: &[RelationType],
    found: trail_yaml::Entry,
) -> Result<(Name, Entry), Error> {
    let trail_yaml::Entry { line, key, value } = found;
    let name: Name = match key.parse() {
        Ok(name) => name,
        Err(_) => return Err(Error::InvalidKey(key)),
    };
    let relation = relation_types
        .iter()
        .any(|relation| relation.as_ref() == &name);
    if let Slot::Field(field) = Slot::of(&key, ty == EntityType::Task, relation)
        && !fields::is_known(ty, field)
    {
        return Err(Error::UnknownKey(key));
    }
    if value == Value::Null {
        return Err(Error::NoValue {
            line,
            key,
            list: relation,
        });
    }
    if !relation {
        return Ok((name, Entry::Value(value)));
    }
    match references(value) {
        Some(items) => Ok((name, Entry::List(items))),
        None => Err(Error::InvalidValue {
            line,
            key,
            source: ValueError::NotAList,
        }),
    }
}

fn references(value: Value) -> Option<Vec<String>> {
    let Value::Array(items) = value else {
        return None;
    };
    items
        .into_iter()
        .map(|item| match item {
            Value::String(text) => Some(text),
            _ => None,
        })
        .collect()
}
