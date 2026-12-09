use trail_schema::Schema;

use crate::{
    BlockPart, Error, ParsedBlock, ParsedFile, block, frontmatter,
    lines::{Line, Lines},
    yaml,
};

/// Reads a task file. The schema says which words are kinds and relation types.
/// Only consider body markers as wide as the body block in the starting document.
pub fn parse_task(
    text: &str,
    schema: &Schema,
    body_width: Option<usize>,
) -> Result<ParsedFile, Error> {
    let mut lines = Lines::new(text);
    lines
        .next()
        .filter(|line| line.text == "---")
        .ok_or(Error::NoOpeningRule)?;
    let (entries, blocks) = split_frontmatter(&mut lines)?;
    let mut file = frontmatter::read(schema, entries, blocks)?;
    file.body = parse_body(lines, body_width, &mut file.blocks)?;
    Ok(file)
}

fn parse_body(
    mut lines: Lines<'_>,
    body_width: Option<usize>,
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
    if let Some(minimum) = body_width
        && let Some((first, boundary)) = lines
            .by_ref()
            .find_map(|line| Some((line, block::boundary(line.text, minimum)?)))
    {
        let misplaced = || Error::MisplacedConflict { line: first.number };
        if first.number != blank.number + 1 {
            return Err(misplaced());
        }
        let block::Boundary::Open(width) = boundary else {
            return Err(Error::MalformedConflict { line: first.number });
        };
        let block = block::read_block(first, &mut lines, width)?;
        if block.part != BlockPart::Body || !lines.remaining.is_empty() {
            return Err(misplaced());
        }
        blocks.push(block);
        return Ok(String::new());
    }
    let mut body = raw.replace("\r\n", "\n");
    if body.ends_with('\n') {
        body.pop();
    }
    Ok(body)
}

/// Reads the lines up to the closing `---`. A conflict block stands for a key,
/// so the lines between two blocks are a mapping of their own.
fn split_frontmatter(
    lines: &mut Lines<'_>,
) -> Result<(Vec<trail_yaml::Entry>, Vec<ParsedBlock>), Error> {
    let mut entries = Vec::new();
    let mut blocks = Vec::new();
    let mut between: Vec<Line<'_>> = Vec::new();
    while let Some(line) = lines.next() {
        if line.text == "---" {
            entries.extend(yaml::read(&between)?);
            return Ok((entries, blocks));
        }
        let Some(block) = block::read(line, lines) else {
            between.push(line);
            continue;
        };
        let block = block?;
        if block.part == BlockPart::Body {
            return Err(Error::MisplacedConflict { line: line.number });
        }
        entries.extend(yaml::read(&between)?);
        between.clear();
        blocks.push(block);
    }
    Err(Error::NoClosingRule)
}
