mod conflicts;
mod lists;
mod messages;
mod parse;
mod render;
mod roundtrip;
mod structure;

fn relation_types() -> Vec<trail_payload::RelationType> {
    ["blocked_by", "depends_on", "related"]
        .map(|name| name.parse().unwrap())
        .to_vec()
}
