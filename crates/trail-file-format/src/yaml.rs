use crate::{Error, lines::Line};

/// The fields that consecutive lines of a file hold, read as YAML (spec 13.4),
/// with their line numbers in the file.
pub(crate) fn read(lines: &[Line<'_>]) -> Result<Vec<trail_yaml::Entry>, Error> {
    let Some(first) = lines.first() else {
        return Ok(Vec::new());
    };
    // The reader counts lines from the start of the text that it gets.
    let mut text = "\n".repeat(first.number - 1);
    for line in lines {
        text.push_str(line.text);
        text.push('\n');
    }
    Ok(trail_yaml::read_mapping(&text)?)
}
