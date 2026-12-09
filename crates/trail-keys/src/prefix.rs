use std::collections::BTreeMap;

use trail_id::EntityId;

use crate::MIN_KEY_LENGTH;

/// Visit the rows in ID order with the length of each one's shortest unique
/// prefix. The visitor borrows the same encoding that sets the length.
pub(crate) fn for_each_unique_prefix<T>(
    items: BTreeMap<EntityId, T>,
    mut visit: impl FnMut(EntityId, &str, usize, T),
) {
    let mut items = items
        .into_iter()
        .map(|(id, value)| (id, id.to_string(), value))
        .peekable();
    let mut previous: Option<String> = None;
    while let Some((id, encoded, value)) = items.next() {
        // The ids are in the order of their text, so only a neighbor can share
        // the most with an id.
        let before = previous.as_deref();
        let after = items.peek().map(|(_, other, _)| other.as_str());
        let length = unique_length(&encoded, before.into_iter().chain(after));
        visit(id, &encoded, length, value);
        previous = Some(encoded);
    }
}

pub(crate) fn unique_length(encoded: &str, others: impl IntoIterator<Item: AsRef<str>>) -> usize {
    let shared = others
        .into_iter()
        .map(|other| {
            encoded
                .bytes()
                .zip(other.as_ref().bytes())
                .take_while(|(a, b)| a == b)
                .count()
        })
        .max()
        .unwrap_or(0);
    MIN_KEY_LENGTH.max(shared + 1)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{BTreeMap, EntityId, for_each_unique_prefix};

    fn id(prefix: &str) -> EntityId {
        format!("{prefix:0<52}").parse().unwrap()
    }

    fn named<T>(ids: BTreeMap<EntityId, T>) -> Vec<(EntityId, String, T)> {
        let mut named = Vec::new();
        for_each_unique_prefix(ids, |id, encoded, length, value| {
            named.push((id, encoded[..length].to_owned(), value));
        });
        named
    }

    fn prefixes(ids: &[&str]) -> Vec<String> {
        named(ids.iter().map(|prefix| (id(prefix), ())).collect())
            .into_iter()
            .map(|(_, prefix, ())| prefix)
            .collect()
    }

    #[test]
    fn an_id_alone_gets_the_minimum_length() {
        assert_eq!(prefixes(&["abcdefg"]), ["abcd"]);
    }

    #[test]
    fn ids_that_share_a_prefix_get_one_symbol_more_than_they_share() {
        assert_eq!(prefixes(&["abcx", "abcy", "abz"]), ["abcx", "abcy", "abz0"]);
        assert_eq!(prefixes(&["ab1", "ab2"]), ["ab10", "ab20"]);
    }

    #[test]
    fn the_minimum_length_holds_when_ids_differ_early() {
        assert_eq!(prefixes(&["a1", "b2"]), ["a100", "b200"]);
    }

    #[test]
    fn no_ids_have_no_prefixes() {
        assert!(prefixes(&[]).is_empty());
    }

    #[test]
    fn each_prefix_comes_with_the_id_and_the_value_that_it_names() {
        let ids = BTreeMap::from([(id("b2"), "second"), (id("a1"), "first")]);

        assert_eq!(
            named(ids),
            [
                (id("a1"), "a100".to_owned(), "first"),
                (id("b2"), "b200".to_owned(), "second"),
            ]
        );
    }
}
