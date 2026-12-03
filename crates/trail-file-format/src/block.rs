use std::fmt;

use trail_id::OpId;
use trail_jcs::Value;
use trail_name_grammar::{Name, TypeName};
use trail_payload::FieldName;

use crate::{
    Error,
    lines::{Line, Lines},
    parse::{invalid_value, key_value},
    scalar,
};

pub(crate) const MIN_MARKER: usize = 7;
pub(crate) const MARKERS: &str = "<|=>+-";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum BlockPart {
    Field(FieldName),
    Placement,
    Body,
}

impl fmt::Display for BlockPart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Field(name) if name.as_str() == "title" => f.write_str("title"),
            Self::Field(name) => write!(f, "field {name}"),
            Self::Placement => f.write_str("placement"),
            Self::Body => f.write_str("body"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum BlockLabel {
    Part(BlockPart),
    Note(NoteLabel),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum NoteLabel {
    Rule { name: String, id: OpId },
    Kind { kind: TypeName, id: OpId },
}

impl fmt::Display for NoteLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rule { name, id }
                if name.starts_with('"') || name.chars().any(char::is_control) =>
            {
                write!(f, "rule {} {id}", scalar::json_string(name))
            }
            Self::Rule { name, id } => write!(f, "rule {name} {id}"),
            Self::Kind { kind, id } => write!(f, "note {kind} {id}"),
        }
    }
}

impl BlockLabel {
    pub(crate) fn keys(&self) -> impl Iterator<Item = &str> {
        match self {
            Self::Part(BlockPart::Field(name)) => [Some(name.as_str()), None, None],
            Self::Part(BlockPart::Placement) => ["project", "kind", "parent"].map(Some),
            Self::Part(BlockPart::Body) | Self::Note(_) => [None, None, None],
        }
        .into_iter()
        .flatten()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum BlockContent {
    Sides {
        base: BlockValue,
        sides: Vec<BlockValue>,
    },
    Note,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BlockValue {
    Field(Value),
    Placement(FilePlacement),
    Body(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePlacement {
    pub project: String,
    pub kind: String,
    pub parent: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedBlock {
    pub label: BlockLabel,
    pub content: BlockContent,
}

pub(crate) fn read(first: Line<'_>, lines: &mut Lines<'_>) -> Option<Result<ParsedBlock, Error>> {
    let width = run(first.text, '<');
    (width >= MIN_MARKER).then(|| read_block(first, lines, width))
}

fn read_block(first: Line<'_>, lines: &mut Lines<'_>, width: usize) -> Result<ParsedBlock, Error> {
    let bad = || Error::MalformedConflict { line: first.number };
    let header = first.text[width..]
        .strip_prefix(" conflict ")
        .ok_or_else(bad)?;
    if let Some(label) = read_note_label(header) {
        let end = format!("{} conflict {header} ends", ">".repeat(width));
        until(lines, &end, width).ok_or_else(bad)?;
        return Ok(ParsedBlock {
            label: BlockLabel::Note(label),
            content: BlockContent::Note,
        });
    }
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
    Ok(ParsedBlock {
        label: BlockLabel::Part(part),
        content: BlockContent::Sides { base, sides },
    })
}

fn read_note_label(header: &str) -> Option<NoteLabel> {
    let (label, id) = header.rsplit_once(' ')?;
    if let Some(name) = label.strip_prefix("rule ") {
        let name = if name.starts_with('"') {
            let Value::String(name) = trail_jcs::parse(name.as_bytes()).ok()? else {
                return None;
            };
            name
        } else {
            name.to_owned()
        };
        return Some(NoteLabel::Rule {
            name,
            id: id.parse().ok()?,
        });
    }
    let kind = label.strip_prefix("note ")?;
    if kind == "rule" {
        return None;
    }
    Some(NoteLabel::Kind {
        kind: kind.parse().ok()?,
        id: id.parse().ok()?,
    })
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
    let field = match title {
        "title" => "title",
        "placement" => return Some(BlockPart::Placement),
        "body" => return Some(BlockPart::Body),
        "field title" => return None,
        _ => title.strip_prefix("field ")?,
    };
    field.parse().ok().map(BlockPart::Field)
}

fn read_value(part: &BlockPart, lines: Vec<Line<'_>>, opening: usize) -> Result<BlockValue, Error> {
    let bad = || Error::InvalidConflictValue { line: opening };
    Ok(match part {
        BlockPart::Body => BlockValue::Body(
            lines
                .iter()
                .map(|line| line.text)
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        BlockPart::Field(name) => match scalar_entries(lines)?.as_slice() {
            [] => BlockValue::Field(Value::Null),
            [(key, value)] if key == name.as_ref() => BlockValue::Field(value.clone()),
            _ => return Err(bad()),
        },
        BlockPart::Placement => {
            let (mut project, mut kind, mut parent) = (None, None, None);
            for (key, value) in scalar_entries(lines)? {
                let Value::String(text) = value else {
                    return Err(bad());
                };
                let slot = match key.as_str() {
                    "project" => &mut project,
                    "kind" => &mut kind,
                    "parent" => &mut parent,
                    _ => return Err(bad()),
                };
                if slot.replace(text).is_some() {
                    return Err(Error::DuplicateKey(key.to_string()));
                }
            }
            BlockValue::Placement(FilePlacement {
                project: project.ok_or_else(bad)?,
                kind: kind.ok_or_else(bad)?,
                parent,
            })
        }
    })
}

fn scalar_entries(lines: Vec<Line<'_>>) -> Result<Vec<(Name, Value)>, Error> {
    lines
        .into_iter()
        .filter(|line| {
            let text = line.text.trim();
            !text.is_empty() && !text.starts_with('#')
        })
        .map(|line| {
            let (key, raw) = key_value(line)?;
            let value = scalar::value(raw).map_err(invalid_value(line.number, key.as_str()))?;
            Ok((key, value))
        })
        .collect()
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

pub(crate) fn looks_like_boundary(line: &str) -> bool {
    let Some(marker @ ('<' | '>')) = line.chars().next() else {
        return false;
    };
    let width = run(line, marker);
    width >= MIN_MARKER && line[width..].starts_with(" conflict ")
}

pub(crate) fn run(line: &str, marker: char) -> usize {
    line.chars().take_while(|&ch| ch == marker).count()
}
