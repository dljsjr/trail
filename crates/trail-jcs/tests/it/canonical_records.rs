use trail_jcs::{Error, parse, parse_canonical};

#[test]
fn accepts_a_text_that_is_its_own_canonical_form() {
    for text in [
        r#"{"a":[1,2.5,"x\n"],"b":{"c":null,"d":true},"e":false}"#,
        r#"[]"#,
        r#"{}"#,
        r#""😂""#,
        "1e+30",
    ] {
        assert_eq!(
            parse_canonical(text.as_bytes()),
            parse(text.as_bytes()),
            "{text}"
        );
    }
}

#[test]
fn rejects_a_text_that_is_valid_json_but_not_canonical() {
    for text in [
        r#"{"a": 1}"#,
        " {}",
        "{}\n",
        r#"{"b":1,"a":2}"#,
        r#"{"\ud83d\ude02":1}"#,
        r#"{"\ufb33":1,"😂":2}"#,
        "[1.0]",
        "[1e2]",
        "[1E30]",
        "[-0]",
        "[0.10]",
        "[9007199254740993]",
        r#"["\u0041"]"#,
        r#"["\/"]"#,
        r#"["\u000F"]"#,
        r#"["\u007f"]"#,
    ] {
        assert_eq!(
            parse_canonical(text.as_bytes()),
            Err(Error::NotCanonical),
            "{text:?}"
        );
    }
}

#[test]
fn rejects_what_is_not_i_json_before_judging_canonicality() {
    assert_eq!(parse_canonical(b"\"\xff\""), Err(Error::InvalidUtf8));
    assert_eq!(
        parse_canonical(br#"{"a":1,"a":1}"#),
        Err(Error::DuplicateMember {
            name: "a".to_owned()
        })
    );
}
