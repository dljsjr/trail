use trail_jcs::Value;
use trail_payload::FieldName;

use crate::{
    Error,
    lines::{Line, Lines},
    parse::{invalid_value, key_value},
    scalar,
};

const MIN_MARKER: usize = 7;
const MARKERS: &str = "<|=>+-";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum BlockPart {
    Field(FieldName),
    Placement,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum BlockLabel {
    Part(BlockPart),
}

impl BlockLabel {
    pub(crate) fn keys(&self) -> impl Iterator<Item = &str> {
        match self {
            Self::Part(BlockPart::Field(name)) => [Some(name.as_str()), None, None],
            Self::Part(BlockPart::Placement) => ["project", "kind", "parent"].map(Some),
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
}

#[derive(Debug, Clone, PartialEq)]
pub enum BlockValue {
    Field(Value),
    Placement(PagePlacement),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PagePlacement {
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
    let title = first.text[width..]
        .strip_prefix(" conflict ")
        .and_then(|label| label.strip_suffix(": side 1 of 2"))
        .ok_or_else(bad)?;
    let part = read_part(title).ok_or_else(bad)?;
    let one = until(lines, &format!("{} base", "|".repeat(width)), width).ok_or_else(bad)?;
    let base = until(lines, &"=".repeat(width), width).ok_or_else(bad)?;
    let end = format!("{} conflict {title}: side 2 of 2", ">".repeat(width));
    let two = until(lines, &end, width).ok_or_else(bad)?;
    let base = read_value(&part, base, first.number)?;
    let sides = [one, two]
        .into_iter()
        .map(|value| read_value(&part, value, first.number))
        .collect::<Result<_, _>>()?;
    Ok(ParsedBlock {
        label: BlockLabel::Part(part),
        content: BlockContent::Sides { base, sides },
    })
}

fn read_part(title: &str) -> Option<BlockPart> {
    let field = match title {
        "title" => "title",
        "placement" => return Some(BlockPart::Placement),
        "field title" => return None,
        _ => title.strip_prefix("field ")?,
    };
    field.parse().ok().map(BlockPart::Field)
}

fn read_value(part: &BlockPart, lines: Vec<Line<'_>>, opening: usize) -> Result<BlockValue, Error> {
    let bad = || Error::InvalidConflictValue { line: opening };
    let fields = lines
        .into_iter()
        .filter(|line| {
            let text = line.text.trim();
            !text.is_empty() && !text.starts_with('#')
        })
        .map(|line| {
            let number = line.number;
            let (key, raw) = key_value(line)?;
            let value = scalar::value(raw).map_err(invalid_value(number, key.as_str()))?;
            Ok((key, value))
        })
        .collect::<Result<Vec<_>, Error>>()?;

    Ok(match part {
        BlockPart::Field(name) => match fields.as_slice() {
            [] => BlockValue::Field(Value::Null),
            [(key, value)] if key == name.as_ref() => BlockValue::Field(value.clone()),
            _ => return Err(bad()),
        },
        BlockPart::Placement => {
            let (mut project, mut kind, mut parent) = (None, None, None);
            for (key, value) in fields {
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
            BlockValue::Placement(PagePlacement {
                project: project.ok_or_else(bad)?,
                kind: kind.ok_or_else(bad)?,
                parent,
            })
        }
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

fn run(line: &str, marker: char) -> usize {
    line.chars().take_while(|&ch| ch == marker).count()
}
