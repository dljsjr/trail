mod conflicts;
mod lists;
mod messages;
mod parse;
mod roundtrip;
mod structure;
mod write;
mod yaml;

fn parse(
    text: &str,
    types: &[trail_payload::RelationType],
) -> Result<trail_file_format::ParsedFile, trail_file_format::Error> {
    trail_file_format::parse_task(text, types, false)
}

fn relation_types() -> Vec<trail_payload::RelationType> {
    ["blocked_by", "depends_on", "related"]
        .map(|name| name.parse().unwrap())
        .to_vec()
}
