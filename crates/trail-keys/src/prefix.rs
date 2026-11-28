use std::collections::BTreeMap;

use trail_config::MinKeyLength;
use trail_id::EntityId;

/// For each id, its shortest prefix that has at least `minimum` symbols and is
/// the prefix of no other id in `ids` (storage spec 2.6, 13.1, 13.4).
pub fn unique_prefixes(ids: &[EntityId], minimum: MinKeyLength) -> BTreeMap<EntityId, String> {
    let mut sorted: Vec<(EntityId, String)> = ids.iter().map(|id| (*id, id.to_string())).collect();
    sorted.sort_unstable();
    let shared_with = |index: Option<usize>, encoded: &str| {
        index
            .and_then(|index| sorted.get(index))
            .map_or(0, |(_, other)| shared_prefix(encoded, other))
    };
    sorted
        .iter()
        .enumerate()
        .map(|(index, (id, encoded))| {
            let shared = shared_with(index.checked_sub(1), encoded)
                .max(shared_with(Some(index + 1), encoded));
            let length = usize::from(minimum.get()).max(shared + 1);
            (*id, encoded[..length].to_owned())
        })
        .collect()
}

pub(crate) fn shared_prefix(left: &str, right: &str) -> usize {
    left.bytes()
        .zip(right.bytes())
        .take_while(|(a, b)| a == b)
        .count()
}
