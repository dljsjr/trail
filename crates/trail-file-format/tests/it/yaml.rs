//! Frontmatter and conflict-block sides read as YAML 1.2 (spec 13.4).

use trail_file_format::{Error, ParsedFile};
use trail_jcs::Value;

use crate::{field, parse, peers, string};

fn read(frontmatter: &str) -> Result<ParsedFile, Error> {
    parse(&format!("---\n{frontmatter}\n---\n"))
}

fn value_of(frontmatter: &str, name: &str) -> Value {
    field(&read(frontmatter).unwrap(), name).unwrap().clone()
}

#[test]
fn a_field_or_a_list_whose_whole_value_is_null_is_refused() {
    for line in [
        "legacy_keys: null",
        "legacy_keys: Null",
        "legacy_keys: NULL",
        "legacy_keys: ~",
        "legacy_keys:",
        "legacy_keys: # only a comment",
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
        value_of("legacy_keys: \"null\"", "legacy_keys"),
        string("null")
    );
    assert_eq!(value_of("legacy_keys: '~'", "legacy_keys"), string("~"));
}

#[test]
fn only_core_booleans_are_booleans() {
    for word in ["yes", "no", "on", "off"] {
        assert_eq!(
            value_of(&format!("legacy_keys: {word}"), "legacy_keys"),
            string(word)
        );
    }
    for word in ["True", "FALSE"] {
        assert!(matches!(
            value_of(&format!("legacy_keys: {word}"), "legacy_keys"),
            Value::Bool(_)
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
        value_of(
            "legacy_keys: |-\n  one\n  two\ntitle: a\n  b",
            "legacy_keys"
        ),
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
            peers(&read(yaml).unwrap(), "depends_on"),
            Some(vec!["APP-k3x9".to_owned(), "APP-7hd2".to_owned()]),
            "{yaml}"
        );
    }
}

#[test]
fn the_yaml_that_trail_refuses_is_refused_with_its_line() {
    for yaml in [
        "legacy_keys: &a x",
        "legacy_keys: *a",
        "legacy_keys: !!str x",
        "<<: {legacy_keys: x}",
        "legacy_keys: x\nlegacy_keys: y",
        "legacy_keys: \"x",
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
    let text = "---\r\ntitle: a\r\nlegacy_keys: |\r\n  one\r\n  two\r\ndepends_on:\r\n- APP-k3x9\r\n---\r\n";

    let file = parse(text).unwrap();

    assert_eq!(field(&file, "title"), Some(&string("a")));
    assert_eq!(field(&file, "legacy_keys"), Some(&string("one\ntwo\n")));
    assert_eq!(
        peers(&file, "depends_on"),
        Some(vec!["APP-k3x9".to_owned()])
    );
}

#[test]
fn a_reference_or_placement_that_cannot_mean_anything_is_refused_with_its_line() {
    for (line, expected) in [
        (
            "depends_on: [APP-k3x9, 'no such']",
            "`no such` isn't a task reference",
        ),
        ("parent: APP-", "`APP-` isn't a task reference"),
        ("parent: 12", "The value must be text"),
        ("project: app", "`app` isn't a project key or ID"),
        ("kind: EPIC", "The kind isn't in Trail's vocabulary"),
    ] {
        let result = read(&format!("title: a\n{line}"));

        let Err(Error::InvalidValue {
            line: 3, source, ..
        }) = &result
        else {
            panic!("{line}: {result:?}");
        };
        assert_eq!(source.to_string(), expected, "{line}");
    }
}
