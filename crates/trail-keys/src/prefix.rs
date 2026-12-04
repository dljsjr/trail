use std::collections::BTreeMap;

use trail_id::EntityId;

use crate::MIN_KEY_LENGTH;

/// Each id of `items` with its shortest prefix that has at least
/// `MIN_KEY_LENGTH` symbols and is the prefix of no other of them (storage spec
/// 2.6, 13.1, 13.4), and with its value. They come in the order of the ids.
pub fn unique_prefixes<T>(
    items: BTreeMap<EntityId, T>,
) -> impl Iterator<Item = (EntityId, String, T)> {
    let mut items = items
        .into_iter()
        .map(|(id, value)| (id, id.to_string(), value))
        .peekable();
    let mut previous: Option<String> = None;
    std::iter::from_fn(move || {
        let (id, encoded, value) = items.next()?;
        // The ids are in the order of their text, so only a neighbor can share
        // the most with an id.
        let before = previous
            .as_deref()
            .map_or(0, |other| shared_prefix(&encoded, other));
        let after = items
            .peek()
            .map_or(0, |(_, other, _)| shared_prefix(&encoded, other));
        let length = MIN_KEY_LENGTH.max(before.max(after) + 1);
        let prefix = encoded[..length].to_owned();
        previous = Some(encoded);
        Some((id, prefix, value))
    })
}

fn shared_prefix(left: &str, right: &str) -> usize {
    left.bytes()
        .zip(right.bytes())
        .take_while(|(a, b)| a == b)
        .count()
}
