use trail_jcs::{Number, Object, Value};
use trail_yaml::{Entry, Error, read_mapping};

fn text(value: &str) -> Value {
    Value::String(value.to_owned())
}

fn entry(line: usize, key: &str, value: Value) -> Entry {
    Entry {
        line,
        key: key.to_owned(),
        value,
    }
}

#[test]
fn the_entries_of_a_mapping_come_in_file_order_with_the_lines_of_their_keys() {
    let entries =
        read_mapping("title: A task\n# a comment\n\ndepends_on:\n  - a\n  - b\nn: 2\n").unwrap();

    assert_eq!(
        entries,
        [
            entry(1, "title", text("A task")),
            entry(4, "depends_on", Value::Array(vec![text("a"), text("b")])),
            entry(7, "n", Value::Number(Number::from(2_u64))),
        ]
    );
}

#[test]
fn text_with_no_content_has_no_entries() {
    for empty in ["", "\n\n", "# only a comment\n"] {
        assert_eq!(read_mapping(empty).unwrap(), [], "{empty:?}");
    }
}

/// The value that `text` gives the key `k`.
fn read(text: &str) -> Value {
    let entries = read_mapping(&format!("k: {text}\n")).unwrap();
    let [entry] = entries.as_slice() else {
        panic!("{entries:?}");
    };
    entry.value.clone()
}

#[test]
fn scalars_follow_the_core_schema() {
    for word in [
        "yes",
        "no",
        "on",
        "off",
        "y",
        "n",
        "1_000",
        "1:30",
        "2026-12-04",
    ] {
        assert_eq!(read(word), text(word), "{word}");
    }
    for (word, value) in [
        ("true", true),
        ("True", true),
        ("TRUE", true),
        ("false", false),
        ("FALSE", false),
    ] {
        assert_eq!(read(word), Value::Bool(value), "{word}");
    }
    for word in ["null", "Null", "NULL", "~", ""] {
        assert_eq!(read(word), Value::Null, "{word:?}");
    }
    for word in [r#""null""#, "'~'", r#""true""#, "'12'"] {
        assert_eq!(read(word), text(word.trim_matches(['"', '\''])), "{word}");
    }
}

#[test]
fn collections_are_arrays_and_objects() {
    let object = Object::new([("a".to_owned(), Value::Array(vec![text("b c")]))]).unwrap();

    assert_eq!(read("{a: [b c]}"), Value::Object(object));
}

#[test]
fn a_key_that_appears_twice_is_refused_however_it_is_spelled() {
    for yaml in [
        "a: 1\na: 2\n",
        "a: 1\n\"a\": 2\n",
        "x: 0\na: {b: 1, b: 2}\n",
    ] {
        let error = read_mapping(yaml).unwrap_err();

        assert!(
            matches!(&error, Error::DuplicateKey { line: 2, key } if key == "a" || key == "b"),
            "{yaml:?}: {error:?}"
        );
    }
}

#[test]
fn an_anchor_is_refused_whether_or_not_an_alias_uses_it() {
    // The line is that of the anchored value.
    for (yaml, line) in [
        ("a: &x 1\n", 1),
        ("a: 0\nb: &x 1\nc: *x\n", 2),
        ("a: [&x 1]\n", 1),
        ("a: 0\nb: &x\n  c: 1\n", 3),
        ("a: &x\n- 1\n", 2),
    ] {
        let error = read_mapping(yaml).unwrap_err();

        assert!(
            matches!(error, Error::Anchor { line: found } if found == line),
            "{yaml:?}: {error:?}"
        );
    }
}

#[test]
fn every_tag_is_refused() {
    for yaml in [
        "a: !!str 1\n",
        "a: ! 1\n",
        "a: !local 1\n",
        "a: !<tag:example.com,2026:x> 1\n",
        "!!str a: 1\n",
        "--- !!map\na: 1\n",
        "a: [x, !!str y]\n",
        "a: !!seq [x]\n",
    ] {
        let error = read_mapping(yaml).unwrap_err();

        assert!(matches!(error, Error::Tag { .. }), "{yaml:?}: {error:?}");
    }
}

#[test]
fn a_merge_key_is_refused() {
    for (yaml, line) in [("<<: {a: 1}\n", 1), ("a: 0\nb: {<<: {c: 1}}\n", 2)] {
        let error = read_mapping(yaml).unwrap_err();

        assert!(
            matches!(error, Error::MergeKey { line: found } if found == line),
            "{yaml:?}: {error:?}"
        );
    }
    assert_eq!(
        read_mapping("\"<<\": 1\n").unwrap()[0].key,
        "<<",
        "a quoted key is only a key"
    );
}

#[test]
fn text_that_isn_t_one_mapping_of_values_that_trail_can_hold_is_refused() {
    let deep = format!("a: {}{}\n", "[".repeat(100_000), "]".repeat(100_000));
    for yaml in [
        "- a\n",
        "just text\n",
        "a: 1\n...\nb: 2\n",
        "a: b: c\n",
        "a: *x\n",
        "a: .nan\n",
        "a: -.inf\n",
        "a: 1e999\n",
        "[a]: 1\n",
        "~: 1\n",
        deep.as_str(),
    ] {
        let error = read_mapping(yaml).unwrap_err();

        assert!(
            matches!(error, Error::Invalid(_)),
            "{:?}: {error:?}",
            &yaml[..yaml.len().min(40)]
        );
    }
}

#[test]
fn an_error_in_the_text_names_its_line() {
    let error = read_mapping("a: 1\nb: 2\nc: d: e\n").unwrap_err();

    let cause = std::error::Error::source(&error).unwrap().to_string();
    assert!(cause.contains("line 3"), "{cause}");
}
