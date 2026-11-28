use trail_jcs::{Error, Number, Object, Value, parse};

fn number(value: f64) -> Value {
    Value::Number(Number::new(value).unwrap())
}

fn object<const N: usize>(members: [(&str, Value); N]) -> Value {
    Value::Object(Object::new(members.map(|(name, value)| (name.to_owned(), value))).unwrap())
}

fn parsed(text: &str) -> Value {
    parse(text.as_bytes()).unwrap()
}

#[test]
fn parses_the_literals() {
    assert_eq!(parsed("null"), Value::Null);
    assert_eq!(parsed("true"), Value::Bool(true));
    assert_eq!(parsed("false"), Value::Bool(false));
}

#[test]
fn parses_numbers_as_doubles() {
    assert_eq!(parsed("0"), number(0.0));
    assert_eq!(parsed("-12"), number(-12.0));
    assert_eq!(parsed("4.50"), number(4.5));
    assert_eq!(parsed("2e-3"), number(0.002));
    assert_eq!(parsed("1E+30"), number(1e30));
}

#[test]
fn parses_arrays_and_objects() {
    assert_eq!(
        parsed(r#"[1, {"a": [], "b": {}}]"#),
        Value::Array(vec![
            number(1.0),
            object([("a", Value::Array(vec![])), ("b", object([]))])
        ])
    );
}

#[test]
fn parses_strings_with_escapes() {
    assert_eq!(
        parsed(r#""a\"\\\/\b\f\n\r\t\u0041""#),
        Value::String("a\"\\/\u{8}\u{c}\n\r\tA".to_owned())
    );
}

#[test]
fn ignores_white_space_between_tokens() {
    assert_eq!(
        parsed(" \t\r\n[ 1 ,\n2 ]\n"),
        Value::Array(vec![number(1.0), number(2.0)])
    );
}

#[test]
fn combines_a_surrogate_pair_into_one_character() {
    assert_eq!(parsed(r#""\ud83d\ude02""#), Value::String("😂".to_owned()));
}

#[test]
fn rejects_a_lone_surrogate() {
    for text in [
        r#""\ud83d""#,
        r#""\ude02""#,
        r#""\ud83dx""#,
        r#""\ud83d\u0041""#,
        r#""\ude02\ud83d""#,
    ] {
        assert!(
            matches!(parse(text.as_bytes()), Err(Error::LoneSurrogate { .. })),
            "{text}"
        );
    }
}

#[test]
fn rejects_duplicate_member_names() {
    for text in [r#"{"a":1,"a":2}"#, r#"{"a":1,"b":2,"\u0061":3}"#] {
        assert_eq!(
            parse(text.as_bytes()),
            Err(Error::DuplicateMember {
                name: "a".to_owned()
            }),
            "{text}"
        );
    }
}

#[test]
fn rejects_a_number_that_is_not_a_finite_double() {
    for text in ["1e999", "-1e999", "[1e400]"] {
        assert!(
            matches!(parse(text.as_bytes()), Err(Error::NumberOutOfRange { .. })),
            "{text}"
        );
    }
}

#[test]
fn rejects_nesting_deeper_than_the_limit() {
    let deep = |levels: usize| format!("{}{}", "[".repeat(levels), "]".repeat(levels));

    assert!(parse(deep(128).as_bytes()).is_ok());
    assert_eq!(parse(deep(129).as_bytes()), Err(Error::TooDeep));
}

#[test]
fn rejects_text_that_is_not_one_json_value() {
    for text in [
        "",
        " ",
        "[1,]",
        "[1 2]",
        "{\"a\":1,}",
        "{a:1}",
        "'a'",
        "01",
        "-",
        "1.",
        ".5",
        "+1",
        "1e",
        "NaN",
        "Infinity",
        "nul",
        "[1]x",
        "[1] [2]",
        "{\"a\" 1}",
        "\"\\x\"",
        "\"\\u00g0\"",
        "\"\\u00\"",
        "\"unterminated",
        "\"tab\there\"",
        "\"new\nline\"",
        "\"\u{1f}\"",
    ] {
        assert!(
            matches!(parse(text.as_bytes()), Err(Error::Syntax { .. })),
            "{text:?}: {:?}",
            parse(text.as_bytes())
        );
    }
}

#[test]
fn rejects_bytes_that_are_not_utf8() {
    assert_eq!(parse(b"\"\xff\""), Err(Error::InvalidUtf8));
    assert_eq!(parse(b"\"\xed\xa0\x80\""), Err(Error::InvalidUtf8));
}
