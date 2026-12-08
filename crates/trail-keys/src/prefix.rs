use std::collections::BTreeMap;

use trail_id::EntityId;

use crate::MIN_KEY_LENGTH;

/// Each id of `items` with its shortest prefix that has at least
/// `MIN_KEY_LENGTH` symbols and is the prefix of no other of them, and with its
/// value. They come in the order of the ids.
pub(crate) fn unique_prefixes<T>(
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{BTreeMap, EntityId, unique_prefixes};

    fn id(prefix: &str) -> EntityId {
        format!("{prefix:0<52}").parse().unwrap()
    }

    /// The prefix of each of `ids`, in the order of the ids.
    fn prefixes(ids: &[&str]) -> Vec<String> {
        let ids: BTreeMap<_, _> = ids.iter().map(|prefix| (id(prefix), ())).collect();
        unique_prefixes(ids).map(|(_, prefix, ())| prefix).collect()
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
        assert_eq!(unique_prefixes(BTreeMap::<_, ()>::new()).count(), 0);
    }

    #[test]
    fn each_prefix_comes_with_the_id_and_the_value_that_it_names() {
        let ids = BTreeMap::from([(id("b2"), "second"), (id("a1"), "first")]);

        let named: Vec<_> = unique_prefixes(ids).collect();

        assert_eq!(
            named,
            [
                (id("a1"), "a100".to_owned(), "first"),
                (id("b2"), "b200".to_owned(), "second"),
            ]
        );
    }
}
