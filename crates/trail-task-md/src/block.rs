use std::fmt;

use trail_jcs::Value;
use trail_payload::FieldName;
use trail_schema::fields;

use crate::{
    Error,
    lines::{Line, Lines},
    yaml,
};

pub(crate) const MIN_MARKER: usize = 7;
pub(crate) const MARKERS: &str = "<|=>+-";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum BlockPart {
    Field(FieldName),
    Body,
}

impl fmt::Display for BlockPart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Field(name) if name == &fields::TITLE => name.fmt(f),
            Self::Field(name) => write!(f, "field {name}"),
            Self::Body => f.write_str("body"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum BlockValue {
    /// `None` for a side without a line: the field has no value.
    Field(Option<Value>),
    Body(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedBlock {
    pub part: BlockPart,
    pub base: BlockValue,
    pub sides: Vec<BlockValue>,
}

pub(crate) fn read(first: Line<'_>, lines: &mut Lines<'_>) -> Option<Result<ParsedBlock, Error>> {
    let width = run(first.text, '<');
    (width >= MIN_MARKER).then(|| read_block(first, lines, width))
}

pub(crate) fn read_block(
    first: Line<'_>,
    lines: &mut Lines<'_>,
    width: usize,
) -> Result<ParsedBlock, Error> {
    let bad = || Error::MalformedConflict { line: first.number };
    let header = first.text[width..]
        .strip_prefix(" conflict ")
        .ok_or_else(bad)?;
    let diff3_label = header.strip_suffix(": side 1 of 2");
    let title = diff3_label.unwrap_or(header);
    let part = read_part(title).ok_or_else(bad)?;
    let sides = if diff3_label.is_some() {
        read_diff3(lines, width, title)
    } else {
        read_snapshot(lines, width, title)
    }
    .ok_or_else(bad)?;
    let base = read_value(&part, sides.base, first.number)?;
    let sides = sides
        .sides
        .into_iter()
        .map(|value| read_value(&part, value, first.number))
        .collect::<Result<_, _>>()?;
    Ok(ParsedBlock { part, base, sides })
}

struct SideLines<'a> {
    base: Vec<Line<'a>>,
    sides: Vec<Vec<Line<'a>>>,
}

fn read_diff3<'a>(lines: &mut Lines<'a>, width: usize, title: &str) -> Option<SideLines<'a>> {
    let one = until(lines, &format!("{} base", "|".repeat(width)), width)?;
    let base = until(lines, &"=".repeat(width), width)?;
    let end = format!("{} conflict {title}: side 2 of 2", ">".repeat(width));
    let two = until(lines, &end, width)?;
    Some(SideLines {
        base,
        sides: vec![one, two],
    })
}

fn read_snapshot<'a>(lines: &mut Lines<'a>, width: usize, title: &str) -> Option<SideLines<'a>> {
    let plus = "+".repeat(width);
    let count = lines
        .next()?
        .text
        .strip_prefix(&format!("{plus} side 1 of "))?;
    let total: usize = count.parse().ok()?;
    if total < 3 || total.to_string() != count {
        return None;
    }
    let side = |index| format!("{plus} side {index} of {total}");
    let first = until(lines, &format!("{} base", "-".repeat(width)), width)?;
    let base = until(lines, &side(2), width)?;
    let mut sides = vec![first];
    for index in 3..=total {
        sides.push(until(lines, &side(index), width)?);
    }
    let end = format!("{} conflict {title} ends", ">".repeat(width));
    sides.push(until(lines, &end, width)?);
    Some(SideLines { base, sides })
}

fn read_part(title: &str) -> Option<BlockPart> {
    if title == fields::TITLE.as_str() {
        return Some(BlockPart::Field(fields::TITLE));
    }
    if title == "body" {
        return Some(BlockPart::Body);
    }
    let field: FieldName = title.strip_prefix("field ")?.parse().ok()?;
    (field != fields::TITLE).then_some(BlockPart::Field(field))
}

fn read_value(part: &BlockPart, lines: Vec<Line<'_>>, opening: usize) -> Result<BlockValue, Error> {
    Ok(match part {
        BlockPart::Body => BlockValue::Body(
            lines
                .iter()
                .map(|line| line.text)
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        BlockPart::Field(name) => match yaml::read(&lines)?.as_slice() {
            [] => BlockValue::Field(None),
            [entry] if entry.key == name.as_str() => match &entry.value {
                Value::Null => {
                    return Err(Error::NoValue {
                        line: entry.line,
                        key: entry.key.clone(),
                        list: false,
                    });
                }
                value => BlockValue::Field(Some(value.clone())),
            },
            _ => return Err(Error::InvalidConflictValue { line: opening }),
        },
    })
}

fn until<'a>(lines: &mut Lines<'a>, expected: &str, width: usize) -> Option<Vec<Line<'a>>> {
    let mut content = Vec::new();
    for line in lines {
        if line.text == expected {
            return Some(content);
        }
        if line
            .text
            .chars()
            .next()
            .is_some_and(|ch| MARKERS.contains(ch) && run(line.text, ch) >= width)
        {
            return None;
        }
        content.push(line);
    }
    None
}

pub(crate) enum Boundary {
    Open(usize),
    Close,
}

pub(crate) fn boundary(line: &str, minimum: usize) -> Option<Boundary> {
    let marker @ ('<' | '>') = line.chars().next()? else {
        return None;
    };
    let width = run(line, marker);
    (width >= minimum && line[width..].starts_with(" conflict ")).then_some(if marker == '<' {
        Boundary::Open(width)
    } else {
        Boundary::Close
    })
}

pub(crate) fn run(line: &str, marker: char) -> usize {
    line.chars().take_while(|&ch| ch == marker).count()
}
