// Test code stops at a failure; shipped code may not (AGENTS.md).
#![allow(clippy::unwrap_used)]

mod round_trip;

use trail_id::EntityId;
use trail_identity_labels::{Candidate, Identities, IdentityNames, LookupRefusal};

pub fn id(prefix: &str) -> EntityId {
    format!("{prefix:0<52}").parse().unwrap()
}

fn named<'a>(prefix: &str, name: &'a str, aliases: &[&'a str]) -> (EntityId, IdentityNames<'a>) {
    (
        id(prefix),
        IdentityNames {
            name,
            aliases: aliases.to_vec(),
        },
    )
}

fn identities<'a>(
    known: impl IntoIterator<Item = (EntityId, IdentityNames<'a>)>,
) -> Identities<'a> {
    known.into_iter().collect()
}

fn ambiguous(name: &str, pairs: [(&str, &str); 2]) -> LookupRefusal {
    LookupRefusal::Ambiguous {
        name: name.into(),
        candidates: pairs
            .map(|(prefix, label)| Candidate {
                id: id(prefix),
                label: label.into(),
            })
            .into(),
    }
}

#[test]
fn an_owned_naming_snapshot_keeps_the_names_after_its_source_is_dropped() {
    let names = {
        let name = String::from("Sam");
        let alias = String::from("sam@work");
        identities([named("abcd", &name, &[&alias])]).into_owned()
    };
    assert_eq!(names.resolve("sam@work"), Ok(id("abcd")));
    assert_eq!(names.label(id("abcd")).as_deref(), Some("Sam"));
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
        Err(ambiguous(
            "Sam",
            [("abcd", "Sam (abcd)"), ("abce", "Sam (abce)")]
        ))
    );
    for spelling in ["Pat", "sam@work (abcd)", "Sam ()"] {
        assert_eq!(
            identities.resolve(spelling),
            Err(LookupRefusal::UnknownName(spelling.to_owned()))
        );
    }
}

#[test]
fn a_qualified_name_can_also_be_a_literal_alias() {
    let spelling = "Sam (night) (ab)";
    let sam = named("abcd", "Sam (night)", &[spelling]);
    assert_eq!(identities(vec![sam]).resolve(spelling), Ok(id("abcd")));

    let all = identities(vec![
        named("abcd", "Sam (night)", &[]),
        named("0000", "Pat", &[spelling]),
    ]);
    assert_eq!(
        all.resolve(spelling),
        Err(ambiguous(
            spelling,
            [("0000", "Pat"), ("abcd", "Sam (night)")]
        ))
    );
}

#[test]
fn an_empty_name_is_a_name() {
    let all = identities(vec![named("abcd", "", &[])]);
    assert_eq!(all.resolve(""), Ok(id("abcd")));
    assert_eq!(all.label(id("abcd")), Some(String::new()));
    assert_eq!(
        all.labels().collect::<Vec<_>>(),
        [(id("abcd"), String::new())]
    );
}

#[test]
fn a_value_in_the_form_of_an_id_is_that_id_whatever_names_exist() {
    let other = id("beef").to_string();
    let missing = id("cafe").to_string();
    let identities = identities(vec![
        named("abcd", &other, &[&missing]),
        named("beef", "Pat", &[]),
    ]);

    assert_eq!(identities.resolve(&other), Ok(id("beef")));
    assert_eq!(
        identities.resolve(&missing),
        Err(LookupRefusal::UnknownId(id("cafe")))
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
fn an_identity_that_no_spelling_singles_out_is_written_as_its_id() {
    let sam = id("beef").to_string();
    let mut taken: Vec<String> = (4..=sam.len())
        .map(|length| format!("Sam ({})", &sam[..length]))
        .collect();
    taken.push("Sam".to_owned());
    let taken: Vec<_> = taken.iter().map(String::as_str).collect();
    let identities = identities([named("beef", "Sam", &[]), named("cafe", "Pat", &taken)]);

    assert_eq!(identities.label(id("beef")), None);
    assert_eq!(identities.label(id("dead")), None);
    assert_eq!(
        identities.labels().collect::<Vec<_>>(),
        [(id("cafe"), "Pat".to_owned())]
    );
}

#[test]
fn a_later_row_for_the_same_id_replaces_its_names() {
    let all = identities([named("abcd", "Sam", &[]), named("abcd", "Pat", &["P"])]);

    assert_eq!(
        all.resolve("Sam"),
        Err(LookupRefusal::UnknownName("Sam".into()))
    );
    assert_eq!(all.resolve("P"), Ok(id("abcd")));
    assert_eq!(
        all.labels().collect::<Vec<_>>(),
        [(id("abcd"), "Pat".to_owned())]
    );
}

/// The reserved identity has no rule of its own here.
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
        Err(ambiguous(
            "UNASSIGNED",
            [("abcd", "UNASSIGNED (abcd)"), ("beef", "UNASSIGNED (beef)")]
        ))
    );
}
