use std::collections::BTreeMap;

use trail_keys::unique_prefixes;

use crate::id;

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
