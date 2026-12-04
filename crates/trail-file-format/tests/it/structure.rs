use trail_file_format::{Entry, Error};
use trail_jcs::Value;

use crate::{parse, relation_types};

fn refused(text: &str) -> Error {
    parse(text, &relation_types()).unwrap_err()
}

#[test]
fn crlf_line_ends_read_as_line_feeds() {
    let lf = "---\ntitle: a\ndepends_on:\n  - b\n---\n\nline 1\nline 2\n";
    let crlf = lf.replace('\n', "\r\n");

    assert_eq!(
        parse(&crlf, &relation_types()).unwrap(),
        parse(lf, &relation_types()).unwrap()
    );
}

#[test]
fn blank_lines_and_full_line_comments_in_the_frontmatter_are_ignored() {
    let file = parse(
        "---\n# a note\n\ntitle: a\n  # indented\n---\n",
        &relation_types(),
    )
    .unwrap();

    assert_eq!(file.frontmatter.iter().count(), 1);
}

#[test]
fn a_file_without_a_body_part_has_an_empty_body() {
    assert_eq!(
        parse("---\ntitle: a\n---\n", &relation_types())
            .unwrap()
            .body,
        ""
    );
    assert_eq!(
        parse("---\ntitle: a\n---", &relation_types()).unwrap().body,
        ""
    );
}

#[test]
fn the_parser_removes_one_line_feed_after_the_body_and_no_more() {
    let body = |text: &str| parse(text, &relation_types()).unwrap().body;

    assert_eq!(body("---\ntitle: a\n---\n\ntext\n"), "text");
    assert_eq!(body("---\ntitle: a\n---\n\ntext\n\n"), "text\n");
    assert_eq!(body("---\ntitle: a\n---\n\n\ntext\n"), "\ntext");
    assert_eq!(body("---\ntitle: a\n---\n\ntext"), "text");
}

#[test]
fn the_body_is_read_verbatim_whatever_lines_it_holds() {
    let file = parse(
        "---\ntitle: a\n---\n\n---\ntitle: b\n<<<<<<< conflict body\n",
        &relation_types(),
    )
    .unwrap();

    assert_eq!(file.body, "---\ntitle: b\n<<<<<<< conflict body");
}

#[test]
fn a_key_that_occurs_twice_is_refused() {
    for text in [
        "---\ntitle: a\ntitle: b\n---\n",
        "---\ndepends_on: [a]\ndepends_on:\n  - b\n---\n",
    ] {
        let result = refused(text);

        assert!(
            matches!(
                result,
                Error::Yaml(trail_yaml::Error::DuplicateKey { line: 3, .. })
            ),
            "{result:?}"
        );
    }
}

#[test]
fn a_file_must_open_and_close_its_frontmatter() {
    assert!(matches!(refused("title: a\n---\n"), Error::NoOpeningRule));
    assert!(matches!(refused("---\ntitle: a\n"), Error::NoClosingRule));
}

#[test]
fn text_must_follow_the_closing_rule_after_a_blank_line() {
    assert!(matches!(
        refused("---\ntitle: a\n---\ntext\n"),
        Error::NoBlankLine
    ));
}

#[test]
fn text_that_is_not_keys_and_values_is_refused() {
    for text in ["title", "title:a", "- a", "title: a\n  nested: b", ": a"] {
        let result = refused(&format!("---\n{text}\n---\n"));

        assert!(matches!(result, Error::Yaml(_)), "{text}: {result:?}");
    }
    for text in ["Title: a", "my-key: a"] {
        let result = refused(&format!("---\n{text}\n---\n"));

        assert!(matches!(result, Error::InvalidKey(_)), "{text}: {result:?}");
    }
}

#[test]
fn a_hand_written_line_after_a_value_does_not_change_it() {
    let file = parse("---\nlegacy_key: \"a\" # b\n---\n", &relation_types()).unwrap();

    assert_eq!(
        file.frontmatter.get("legacy_key"),
        Some(&Entry::Value(Value::String("a".to_owned())))
    );
}
