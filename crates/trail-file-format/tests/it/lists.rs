use trail_file_format::{Error, ValueError};

use crate::{parse, peers};

fn list_of(frontmatter: &str) -> Vec<String> {
    let file = parse(&format!("---\n{frontmatter}\n---\n")).unwrap();
    peers(&file, "depends_on").expect("a list")
}

#[test]
fn a_block_list_holds_one_item_per_line() {
    assert_eq!(
        list_of("depends_on:\n  - APP-k3x9\n  - APP-7hd2"),
        ["APP-k3x9", "APP-7hd2"]
    );
}

#[test]
fn a_block_list_item_may_be_quoted_or_followed_by_a_comment() {
    assert_eq!(
        list_of(
            "depends_on:\n  - \"APP-k3x9\" # first\n  - 'APP-7hd2'\n  - \"42\" # an id of digits"
        ),
        ["APP-k3x9", "APP-7hd2", "42"]
    );
}

#[test]
fn a_flow_list_holds_items_between_brackets() {
    assert_eq!(
        list_of("depends_on: [APP-k3x9, APP-7hd2]"),
        ["APP-k3x9", "APP-7hd2"]
    );
    assert_eq!(list_of("depends_on: []"), Vec::<String>::new());
    assert_eq!(
        list_of(r#"depends_on: ["APP-k3x9", 'APP-7hd2', k3x9] # three"#),
        ["APP-k3x9", "APP-7hd2", "k3x9"]
    );
}

#[test]
fn a_relation_key_with_anything_but_a_list_of_text_is_refused() {
    for value in ["APP-k3x9", "[42]", "[[a]]", "[~]", "{a: b}"] {
        let result = parse(&format!("---\ndepends_on: {value}\n---\n"));

        assert!(
            matches!(
                &result,
                Err(Error::InvalidValue {
                    line: 2,
                    source: ValueError::NotAList,
                    ..
                })
            ),
            "{value}: {result:?}"
        );
    }
}

#[test]
fn a_flow_list_with_an_empty_item_or_no_end_is_refused() {
    for text in ["[a,,b]", "[a, b", "[a, b] c"] {
        let result = parse(&format!("---\ndepends_on: {text}\n---\n"));
        assert!(matches!(result, Err(Error::Yaml(_))), "{text}: {result:?}");
    }
}
