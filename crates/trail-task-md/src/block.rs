use std::fmt;

use trail_jcs::Value;
use trail_log::Sides;
use trail_payload::FieldName;
use trail_schema::fields;

use crate::{
    Error, ParentReference, ValueError, body, frontmatter,
    lines::{Line, Lines},
    yaml,
};

pub(crate) const MIN_MARKER: usize = 7;
pub(crate) const MARKERS: &str = "<|=>+-";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum BlockPart {
    Field(FieldName),
    Parent,
    Body,
}

impl fmt::Display for BlockPart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Field(name) if name == &fields::TITLE => name.fmt(f),
            Self::Field(name) => write!(f, "field {name}"),
            Self::Parent => f.write_str("parent"),
            Self::Body => f.write_str("body"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BlockValues<T> {
    pub base: T,
    pub sides: Sides<T>,
}

pub(crate) enum FrontmatterBlock {
    Field(FieldName, BlockValues<Option<Value>>),
    Parent(BlockValues<ParentReference>),
}

pub(crate) enum ParsedBlock {
    Frontmatter(FrontmatterBlock),
    Body(BlockValues<String>),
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
    let lines = if diff3_label.is_some() {
        read_diff3(lines, width, title)
    } else {
        read_snapshot(lines, width, title)
    }
    .ok_or_else(bad)?;
    match part {
        BlockPart::Field(name) => {
            let values = lines.try_map(|lines| read_field(&name, lines, first.number))?;
            Ok(ParsedBlock::Frontmatter(FrontmatterBlock::Field(
                name, values,
            )))
        }
        BlockPart::Parent => {
            let values = lines.try_map(|lines| read_parent(lines, first.number))?;
            Ok(ParsedBlock::Frontmatter(FrontmatterBlock::Parent(values)))
        }
        BlockPart::Body => Ok(ParsedBlock::Body(BlockValues {
            base: body::read(lines.base),
            sides: Sides {
                first: body::read(lines.sides.first),
                second: body::read(lines.sides.second),
                rest: lines.sides.rest.into_iter().map(body::read).collect(),
            },
        })),
    }
}

type SideLines<'a> = BlockValues<Vec<Line<'a>>>;

impl<T> BlockValues<T> {
    fn try_map<U, E>(self, mut read: impl FnMut(T) -> Result<U, E>) -> Result<BlockValues<U>, E> {
        Ok(BlockValues {
            base: read(self.base)?,
            sides: self.sides.try_map(read)?,
        })
    }
}

fn read_diff3<'a>(lines: &mut Lines<'a>, width: usize, title: &str) -> Option<SideLines<'a>> {
    let one = until(lines, &format!("{} base", "|".repeat(width)), width)?;
    let base = until(lines, &"=".repeat(width), width)?;
    let end = format!("{} conflict {title}: side 2 of 2", ">".repeat(width));
    let two = until(lines, &end, width)?;
    Some(SideLines {
        base,
        sides: Sides {
            first: one,
            second: two,
            rest: vec![],
        },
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
    let second = until(lines, &side(3), width)?;
    let mut rest = Vec::new();
    for index in 4..=total {
        rest.push(until(lines, &side(index), width)?);
    }
    let end = format!("{} conflict {title} ends", ">".repeat(width));
    rest.push(until(lines, &end, width)?);
    Some(SideLines {
        base,
        sides: Sides {
            first,
            second,
            rest,
        },
    })
}

fn read_part(title: &str) -> Option<BlockPart> {
    if title == fields::TITLE.as_str() {
        return Some(BlockPart::Field(fields::TITLE));
    }
    match title {
        "body" => return Some(BlockPart::Body),
        "parent" => return Some(BlockPart::Parent),
        _ => (),
    }
    let field: FieldName = title.strip_prefix("field ")?.parse().ok()?;
    (field != fields::TITLE).then_some(BlockPart::Field(field))
}

fn read_field(
    name: &FieldName,
    lines: Vec<Line<'_>>,
    opening: usize,
) -> Result<Option<Value>, Error> {
    let mut entries = yaml::read(&lines)?.into_iter();
    match (entries.next(), entries.next()) {
        (None, _) => Ok(None),
        (Some(entry), None) if entry.key == name.as_str() => match entry.value {
            Value::Null => Err(Error::NoValue {
                line: entry.line,
                key: entry.key,
                list: false,
            }),
            value => Ok(Some(value)),
        },
        _ => Err(Error::InvalidConflictValue { line: opening }),
    }
}

fn read_parent(lines: Vec<Line<'_>>, opening: usize) -> Result<ParentReference, Error> {
    let mut entries = yaml::read(&lines)?.into_iter();
    let (Some(entry), None) = (entries.next(), entries.next()) else {
        return Err(Error::InvalidConflictValue { line: opening });
    };
    if entry.value == Value::Null {
        return Err(Error::NoValue {
            line: entry.line,
            key: entry.key,
            list: false,
        });
    }
    match entry.key.as_str() {
        "project" => frontmatter::project(entry.value).map(ParentReference::Project),
        "parent" => frontmatter::task_value(entry.value).map(ParentReference::Task),
        _ => return Err(Error::InvalidConflictValue { line: opening }),
    }
    .map_err(|source: ValueError| Error::InvalidValue {
        line: entry.line,
        key: entry.key,
        source,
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
