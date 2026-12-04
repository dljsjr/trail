//! Frontmatter and conflict-block sides read as YAML 1.2 (spec 13.4).

use trail_file_format::{Entry, Error};
use trail_jcs::Value;

use crate::{parse, relation_types};

fn read(frontmatter: &str) -> Result<trail_file_format::ParsedFile, Error> {
    parse(&format!("---\n{frontmatter}\n---\n"), &relation_types())
}

fn value_of(frontmatter: &str, key: &str) -> Entry {
    read(frontmatter)
        .unwrap()
        .frontmatter
        .get(key)
        .unwrap()
        .clone()
}

fn string(text: &str) -> Entry {
    Entry::Value(Value::String(text.to_owned()))
}

#[test]
fn a_field_or_a_list_whose_whole_value_is_null_is_refused() {
    for line in [
        "legacy_key: null",
        "legacy_key: Null",
        "legacy_key: NULL",
        "legacy_key: ~",
        "legacy_key:",
        "legacy_key: # only a comment",
        "depends_on:",
        "depends_on: ~",
    ] {
        let result = read(&format!("title: a\n{line}"));

        assert!(
            matches!(result, Err(Error::NoValue { line: 3, .. })),
            "{line}: {result:?}"
        );
    }
    assert_eq!(
        value_of("legacy_key: \"null\"", "legacy_key"),
        string("null")
    );
    assert_eq!(value_of("legacy_key: '~'", "legacy_key"), string("~"));
}

#[test]
fn only_core_booleans_are_booleans() {
    for word in ["yes", "no", "on", "off"] {
        assert_eq!(
            value_of(&format!("legacy_key: {word}"), "legacy_key"),
            string(word)
        );
    }
    for word in ["True", "FALSE"] {
        assert!(matches!(
            value_of(&format!("legacy_key: {word}"), "legacy_key"),
            Entry::Value(Value::Bool(_))
        ));
    }
}

#[test]
fn a_space_and_hash_start_a_comment_in_a_title() {
    assert_eq!(
        value_of("title: Fix crash #12", "title"),
        string("Fix crash")
    );
}

#[test]
fn a_string_may_take_several_lines() {
    assert_eq!(
        value_of("legacy_key: |-\n  one\n  two\ntitle: a\n  b", "legacy_key"),
        string("one\ntwo")
    );
    assert_eq!(value_of("title: a\n  b", "title"), string("a b"));
}

#[test]
fn a_relation_list_may_be_a_block_list_without_indentation_or_an_unquoted_flow_list() {
    for yaml in [
        "depends_on:\n- APP-k3x9\n- APP-7hd2",
        "depends_on: [APP-k3x9,\n  APP-7hd2]",
    ] {
        assert_eq!(
            value_of(yaml, "depends_on"),
            Entry::List(vec!["APP-k3x9".to_owned(), "APP-7hd2".to_owned()]),
            "{yaml}"
        );
    }
}

#[test]
fn the_yaml_that_trail_refuses_is_refused_with_its_line() {
    for yaml in [
        "legacy_key: &a x",
        "legacy_key: *a",
        "legacy_key: !!str x",
        "<<: {legacy_key: x}",
        "legacy_key: x\nlegacy_key: y",
        "legacy_key: \"x",
    ] {
        let result = read(&format!("title: a\n{yaml}"));

        let Err(Error::Yaml(error)) = result else {
            panic!("{yaml}: {result:?}");
        };
        let report = format!(
            "{error}: {:?}",
            std::error::Error::source(&error).map(ToString::to_string)
        )
        .to_lowercase();
        assert!(
            report.contains("line 3")
                || report.contains("line 4")
                || report.contains("appears twice"),
            "{yaml}: {report}"
        );
    }
}

const BLOCK: &str = "\
<<<<<<< conflict field priority: side 1 of 2
priority: HIGH
||||||| base
priority: MEDIUM
=======
priority: LOW
>>>>>>> conflict field priority: side 2 of 2";

#[test]
fn a_block_side_is_read_as_yaml_too() {
    let nothing = read(&BLOCK.replace("priority: HIGH", "priority: ~"));
    assert!(
        matches!(nothing, Err(Error::NoValue { line: 3, .. })),
        "{nothing:?}"
    );
    let anchored = read(&BLOCK.replace("priority: LOW", "priority: &a LOW"));
    assert!(
        matches!(
            anchored,
            Err(Error::Yaml(trail_yaml::Error::Anchor { line: 7 }))
        ),
        "{anchored:?}"
    );
}

#[test]
fn a_conflict_block_stands_only_between_keys() {
    let result = read(&format!("depends_on:\n{BLOCK}\n  - APP-k3x9"));

    assert!(result.is_err(), "{result:?}");
}

#[test]
fn a_key_may_not_repeat_across_a_conflict_block() {
    for yaml in [
        format!("priority: LOW\n{BLOCK}"),
        format!("{BLOCK}\npriority: LOW"),
        format!("{BLOCK}\n{BLOCK}"),
        format!("title: a\n{BLOCK}\ntitle: b"),
    ] {
        let result = read(&yaml);

        assert!(
            matches!(result, Err(Error::DuplicateKey(_))),
            "{yaml}: {result:?}"
        );
    }
}

#[test]
fn crlf_line_ends_leave_no_carriage_return_in_a_value() {
    let text = "---\r\ntitle: a\r\nlegacy_key: |\r\n  one\r\n  two\r\ndepends_on:\r\n- APP-k3x9\r\n---\r\n";

    let file = parse(text, &relation_types()).unwrap();

    assert_eq!(file.frontmatter.get("title"), Some(&string("a")));
    assert_eq!(
        file.frontmatter.get("legacy_key"),
        Some(&string("one\ntwo\n"))
    );
    assert_eq!(
        file.frontmatter.get("depends_on"),
        Some(&Entry::List(vec!["APP-k3x9".to_owned()]))
    );
}
