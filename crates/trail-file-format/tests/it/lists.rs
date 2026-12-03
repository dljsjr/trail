use trail_file_format::{Entry, Error, ValueError};

use crate::{parse, relation_types};

fn list_of(frontmatter: &str) -> Vec<String> {
    let file = parse(&format!("---\n{frontmatter}\n---\n"), &relation_types()).unwrap();
    let Some(Entry::List(items)) = file.frontmatter.get("depends_on") else {
        panic!("no list");
    };
    items.clone()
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
        list_of("depends_on:\n  - \"APP-k3x9\" # first\n  - 'APP-7hd2'\n  - 42 # a number-like id"),
        ["APP-k3x9", "APP-7hd2", "42"]
    );
}

#[test]
fn a_relation_key_with_no_items_is_an_empty_list() {
    assert_eq!(list_of("depends_on:"), Vec::<String>::new());
    assert_eq!(list_of("depends_on: # none"), Vec::<String>::new());
}

#[test]
fn a_flow_list_holds_items_between_brackets() {
    assert_eq!(
        list_of("depends_on: [APP-k3x9, APP-7hd2]"),
        ["APP-k3x9", "APP-7hd2"]
    );
    assert_eq!(list_of("depends_on: []"), Vec::<String>::new());
    assert_eq!(
        list_of(r#"depends_on: ["APP-k3x9", 'a, ]b', C-1] # two"#),
        ["APP-k3x9", "a, ]b", "C-1"]
    );
}

#[test]
fn a_relation_key_with_a_scalar_is_refused() {
    let error = parse("---\ndepends_on: APP-k3x9\n---\n", &relation_types()).unwrap_err();

    assert_eq!(
        error,
        Error::InvalidValue {
            line: 2,
            key: "depends_on".to_owned(),
            source: ValueError::NotAList
        }
    );
}

#[test]
fn a_flow_list_with_an_empty_item_or_no_end_is_refused() {
    for text in ["[a,,b]", "[a, b", "[a, b] c", "[a b c"] {
        let result = parse(
            &format!("---\ndepends_on: {text}\n---\n"),
            &relation_types(),
        );
        assert!(
            matches!(result, Err(Error::InvalidValue { .. })),
            "{text}: {result:?}"
        );
    }
}

#[test]
fn a_list_item_outside_a_list_is_refused() {
    assert_eq!(
        parse("---\ntitle: x\n  - a\n---\n", &relation_types()).unwrap_err(),
        Error::ItemOutsideList { line: 3 }
    );
    assert_eq!(
        parse("---\n- a\n---\n", &relation_types()).unwrap_err(),
        Error::ItemOutsideList { line: 2 }
    );
}
