use trail_keys::unique_prefixes;

use crate::id;

fn prefixes(ids: &[&str], minimum: u8) -> Vec<String> {
    let ids: Vec<_> = ids.iter().map(|prefix| id(prefix)).collect();
    let by_id = unique_prefixes(&ids, minimum.try_into().unwrap());
    ids.iter().map(|id| by_id[id].clone()).collect()
}

#[test]
fn an_id_alone_gets_the_minimum_length() {
    assert_eq!(prefixes(&["abcdefg"], 4), ["abcd"]);
}

#[test]
fn ids_that_share_a_prefix_get_one_symbol_more_than_they_share() {
    assert_eq!(
        prefixes(&["abcx", "abcy", "abz"], 2),
        ["abcx", "abcy", "abz"]
    );
    assert_eq!(prefixes(&["ab1", "ab2"], 1), ["ab1", "ab2"]);
}

#[test]
fn the_minimum_length_holds_when_ids_differ_early() {
    assert_eq!(prefixes(&["a1", "b2"], 3), ["a10", "b20"]);
}

#[test]
fn no_ids_have_no_prefixes() {
    assert!(unique_prefixes(&[], 4.try_into().unwrap()).is_empty());
}
