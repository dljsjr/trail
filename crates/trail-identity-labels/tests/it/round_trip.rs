use hegel::{PrintableGenerator, TestCase, generators as gs};
use trail_id::EntityId;
use trail_identity_labels::{Identities, IdentityNames};

use crate::id;

/// Names that collide with one another, with ids, and with prefixed spellings.
fn spelling() -> impl PrintableGenerator<String> {
    gs::sampled_from(vec![
        String::new(),
        "Sam".to_owned(),
        "Pat".to_owned(),
        "Sam (abcd)".to_owned(),
        "Sam (abcda)".to_owned(),
        "Sam (abcd) (beef)".to_owned(),
        id("abcdab").to_string(),
        id("beef").to_string(),
    ])
}

#[hegel::test]
fn every_written_reference_reads_back_as_its_identity(tc: TestCase) {
    let names: [_; 4] = tc.draw(gs::arrays(hegel::tuples!(
        spelling(),
        gs::vecs(spelling()).max_size(2)
    )));
    let ids = ["abcdab", "abcdac", "beef", "cafe"].map(id);
    let identities: Identities<'_> = ids
        .iter()
        .zip(&names)
        .map(|(&id, (name, aliases))| {
            (
                id,
                IdentityNames {
                    name,
                    aliases: aliases.iter().map(String::as_str).collect(),
                },
            )
        })
        .collect();

    for id in ids {
        let written: String = identities.label(id).unwrap_or_else(|| id.to_string());
        assert_eq!(
            identities.resolve(&written),
            Ok::<EntityId, _>(id),
            "{written}"
        );
    }
}
