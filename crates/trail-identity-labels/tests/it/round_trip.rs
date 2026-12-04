use proptest::{collection::vec, option, prelude::*, sample::select};
use trail_id::EntityId;
use trail_identity_labels::{Identities, IdentityNames};

use crate::id;

/// Names that collide with one another, with ids, and with prefixed spellings.
fn spelling() -> impl Strategy<Value = String> {
    select(vec![
        "Sam".to_owned(),
        "Pat".to_owned(),
        "Sam (abcd)".to_owned(),
        "Sam (abcda)".to_owned(),
        "Sam (abcd) (beef)".to_owned(),
        id("abcdab").to_string(),
        id("beef").to_string(),
    ])
}

proptest! {
    #[test]
    fn every_written_reference_reads_back_as_its_identity(
        names in vec((option::of(spelling()), vec(spelling(), 0..3)), 4),
    ) {
        let ids = ["abcdab", "abcdac", "beef", "cafe"].map(id);
        let known = ids
            .iter()
            .zip(&names)
            .map(|(&id, (name, aliases))| IdentityNames {
                id,
                name: name.as_deref(),
                aliases: aliases.iter().map(String::as_str).collect(),
            })
            .collect();
        let identities = Identities::new(known, Default::default());

        for id in ids {
            let written: String = identities.label(id).unwrap_or_else(|| id.to_string());
            prop_assert_eq!(identities.resolve(&written), Ok::<EntityId, _>(id), "{}", written);
        }
    }
}
