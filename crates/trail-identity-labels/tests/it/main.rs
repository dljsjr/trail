// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(clippy::unwrap_used)]

mod round_trip;

use trail_id::EntityId;
use trail_identity_labels::{Identities, IdentityNames, Unresolved};

pub fn id(prefix: &str) -> EntityId {
    format!("{prefix:0<52}").parse().unwrap()
}

fn named<'a>(prefix: &str, name: &'a str, aliases: &[&'a str]) -> IdentityNames<'a> {
    IdentityNames {
        id: id(prefix),
        name: Some(name),
        aliases: aliases.to_vec(),
    }
}

fn identities(known: Vec<IdentityNames<'_>>) -> Identities<'_> {
    Identities::new(known)
}

#[test]
fn an_identity_is_found_by_its_name_an_alias_or_its_name_with_an_id_prefix() {
    let identities = identities(vec![
        named("abcd", "Sam", &["sam@work"]),
        named("abce", "Sam", &[]),
    ]);

    assert_eq!(identities.resolve("sam@work"), Ok(id("abcd")));
    assert_eq!(identities.resolve("Sam (abce)"), Ok(id("abce")));
    assert_eq!(
        identities.resolve("Sam"),
        Err(Unresolved::Ambiguous(vec![id("abcd"), id("abce")]))
    );
    assert_eq!(identities.resolve("Pat"), Err(Unresolved::Unknown));
    assert_eq!(
        identities.resolve("sam@work (abcd)"),
        Err(Unresolved::Unknown)
    );
    assert_eq!(identities.resolve("Sam ()"), Err(Unresolved::Unknown));
}

#[test]
fn a_value_in_the_form_of_an_id_is_that_id_whatever_names_exist() {
    let other = id("beef").to_string();
    let identities = identities(vec![named("abcd", &other, &[]), named("beef", "Pat", &[])]);

    assert_eq!(identities.resolve(&other), Ok(id("beef")));
    assert_eq!(
        identities.resolve(&id("cafe").to_string()),
        Err(Unresolved::UnknownId(id("cafe")))
    );
}

#[test]
fn a_reference_is_written_as_the_name_that_only_its_identity_has() {
    let identities = identities(vec![named("abcd", "Sam", &["sam@work"])]);

    assert_eq!(identities.label(id("abcd")), Some("Sam".to_owned()));
}

#[test]
fn a_name_that_also_calls_another_identity_gets_the_shortest_id_prefix_that_tells_them_apart() {
    let identities = identities(vec![
        named("abcdab", "Sam", &[]),
        named("abcdac", "Sam", &[]),
        named("beef", "Pat", &[]),
        named("cafe", "Samuel", &["Pat"]),
    ]);

    assert_eq!(
        identities.label(id("abcdab")),
        Some("Sam (abcdab)".to_owned())
    );
    assert_eq!(identities.label(id("beef")), Some("Pat (beef)".to_owned()));
    assert_eq!(identities.label(id("cafe")), Some("Samuel".to_owned()));
}

#[test]
fn a_name_in_the_form_of_an_id_is_never_written_alone() {
    let other = id("beef").to_string();
    let identities = identities(vec![named("abcd", &other, &[]), named("beef", "Pat", &[])]);

    assert_eq!(
        identities.label(id("abcd")),
        Some(format!("{other} (abcd)"))
    );
}

#[test]
fn a_prefix_grows_past_an_identity_that_is_literally_named_like_it() {
    let identities = identities(vec![
        named("abcdab", "Sam", &[]),
        named("beef", "Sam", &[]),
        named("cafe", "Sam (abcd)", &[]),
    ]);

    assert_eq!(
        identities.label(id("abcdab")),
        Some("Sam (abcda)".to_owned())
    );
}

#[test]
fn an_identity_without_a_name_or_that_no_spelling_singles_out_is_written_as_its_id() {
    let unnamed = IdentityNames {
        id: id("abcd"),
        name: None,
        aliases: vec!["anon"],
    };
    let sam = id("beef").to_string();
    let mut taken: Vec<String> = (4..=sam.len())
        .map(|length| format!("Sam ({})", &sam[..length]))
        .collect();
    taken.push("Sam".to_owned());
    let squatter = IdentityNames {
        id: id("cafe"),
        name: Some("Pat"),
        aliases: taken.iter().map(String::as_str).collect(),
    };
    let identities = identities(vec![unnamed, named("beef", "Sam", &[]), squatter]);

    assert_eq!(identities.label(id("abcd")), None);
    assert_eq!(identities.label(id("beef")), None);
    assert_eq!(identities.label(id("dead")), None);
}

/// The reserved identity (spec 5.4) has no rule of its own here.
#[test]
fn an_identity_that_a_person_names_unassigned_is_told_apart_from_the_reserved_one() {
    let identities = identities(vec![
        named("abcd", "UNASSIGNED", &[]),
        named("beef", "UNASSIGNED", &[]),
    ]);

    assert_eq!(
        identities.label(id("abcd")),
        Some("UNASSIGNED (abcd)".to_owned())
    );
    assert_eq!(
        identities.resolve("UNASSIGNED"),
        Err(Unresolved::Ambiguous(vec![id("abcd"), id("beef")]))
    );
}
