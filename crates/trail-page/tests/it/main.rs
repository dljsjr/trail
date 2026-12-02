mod conflicts;
mod lists;
mod messages;
mod parse;
mod render;
mod roundtrip;
mod structure;

fn parse(
    text: &str,
    types: &[trail_payload::RelationType],
) -> Result<trail_page::Page, trail_page::Error> {
    trail_page::parse(text, types, false)
}

fn relation_types() -> Vec<trail_payload::RelationType> {
    ["blocked_by", "depends_on", "related"]
        .map(|name| name.parse().unwrap())
        .to_vec()
}
