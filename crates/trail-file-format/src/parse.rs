use trail_schema::Schema;

use crate::{
    BlockPart, Error, ParsedBlock, ParsedFile, block, frontmatter,
    frontmatter::FileType,
    lines::{Line, Lines},
    yaml,
};

/// Reads a task file. The schema says which words are kinds and relation types.
/// Read body conflict markers only if the body was in conflict when written.
pub fn parse_task(
    text: &str,
    schema: &Schema,
    body_in_conflict: bool,
) -> Result<ParsedFile, Error> {
    parse(text, FileType::Task(schema), body_in_conflict)
}

/// Reads a project file. Read body conflict markers only if the body was in conflict when written.
pub fn parse_project(text: &str, body_in_conflict: bool) -> Result<ParsedFile, Error> {
    parse(text, FileType::Project, body_in_conflict)
}

fn parse(text: &str, file_type: FileType<'_>, body_in_conflict: bool) -> Result<ParsedFile, Error> {
    let mut lines = Lines::new(text);
    lines
        .next()
        .filter(|line| line.text == "---")
        .ok_or(Error::NoOpeningRule)?;
    let (entries, blocks) = split_frontmatter(&mut lines)?;
    let mut file = frontmatter::read(file_type, entries, blocks)?;
    file.body = parse_body(lines, body_in_conflict, &mut file.blocks)?;
    Ok(file)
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
