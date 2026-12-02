use trail_payload::FieldName;

use crate::{
    Error,
    lines::{Line, Lines},
};

const MIN_MARKER: usize = 7;
const MARKERS: &str = "<|=>+-";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum BlockPart {
    Field(FieldName),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum BlockLabel {
    Part(BlockPart),
}

impl BlockLabel {
    pub(crate) fn keys(&self) -> impl Iterator<Item = &str> {
        match self {
            Self::Part(BlockPart::Field(name)) => [Some(name.as_str()), None, None],
        }
        .into_iter()
        .flatten()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockContent {
    Sides {
        base: Vec<String>,
        sides: Vec<Vec<String>>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedBlock {
    pub label: BlockLabel,
    pub content: BlockContent,
    /// The original bytes, including the closing marker's line ending if present.
    pub raw: String,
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
    let field = if title == "title" {
        "title"
    } else {
        title.strip_prefix("field ").ok_or_else(bad)?
    }
    .parse()
    .map_err(|_| bad())?;
    let one = until(lines, &format!("{} base", "|".repeat(width)), width).ok_or_else(bad)?;
    let base = until(lines, &"=".repeat(width), width).ok_or_else(bad)?;
    let end = format!("{} conflict {title}: side 2 of 2", ">".repeat(width));
    let two = until(lines, &end, width).ok_or_else(bad)?;
    Ok(ParsedBlock {
        label: BlockLabel::Part(BlockPart::Field(field)),
        content: BlockContent::Sides {
            base,
            sides: vec![one, two],
        },
        raw: first.from_here[..first.from_here.len() - lines.remaining.len()].to_owned(),
    })
}

fn until(lines: &mut Lines<'_>, expected: &str, width: usize) -> Option<Vec<String>> {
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
        content.push(line.text.to_owned());
    }
    None
}

fn run(line: &str, marker: char) -> usize {
    line.chars().take_while(|&ch| ch == marker).count()
}
