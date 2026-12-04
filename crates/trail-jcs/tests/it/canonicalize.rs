use trail_jcs::{Number, Value, canonicalize, canonicalize_object, parse};

fn canonical_text(input: &str) -> String {
    let value = parse(input.as_bytes()).unwrap();
    String::from_utf8(canonicalize(&value).unwrap()).unwrap()
}

#[test]
fn writes_numbers_as_ecmascript_does() {
    // RFC 8785, appendix B, table 1: IEEE 754 bits and the JSON representation.
    let samples: [(u64, &str); 24] = [
        (0x0000000000000000, "0"),
        (0x8000000000000000, "0"),
        (0x0000000000000001, "5e-324"),
        (0x8000000000000001, "-5e-324"),
        (0x7fefffffffffffff, "1.7976931348623157e+308"),
        (0xffefffffffffffff, "-1.7976931348623157e+308"),
        (0x4340000000000000, "9007199254740992"),
        (0xc340000000000000, "-9007199254740992"),
        (0x4430000000000000, "295147905179352830000"),
        (0x44b52d02c7e14af5, "9.999999999999997e+22"),
        (0x44b52d02c7e14af6, "1e+23"),
        (0x44b52d02c7e14af7, "1.0000000000000001e+23"),
        (0x444b1ae4d6e2ef4e, "999999999999999700000"),
        (0x444b1ae4d6e2ef4f, "999999999999999900000"),
        (0x444b1ae4d6e2ef50, "1e+21"),
        (0x3eb0c6f7a0b5ed8c, "9.999999999999997e-7"),
        (0x3eb0c6f7a0b5ed8d, "0.000001"),
        (0x41b3de4355555553, "333333333.3333332"),
        (0x41b3de4355555554, "333333333.33333325"),
        (0x41b3de4355555555, "333333333.3333333"),
        (0x41b3de4355555556, "333333333.3333334"),
        (0x41b3de4355555557, "333333333.33333343"),
        (0xbecbf647612f3696, "-0.0000033333333333333333"),
        (0x43143ff3c1cb0959, "1424953923781206.2"),
    ];
    for (bits, expected) in samples {
        let value = Value::Number(Number::new(f64::from_bits(bits)).unwrap());

        assert_eq!(
            canonicalize(&value).unwrap(),
            expected.as_bytes(),
            "{bits:016x}"
        );
    }
}

#[test]
fn escapes_only_what_rfc_8785_requires() {
    let value = Value::String("\"\\\u{8}\u{c}\n\r\t\u{0}\u{1f}\u{7f}/é€😂\u{2028}".to_owned());

    assert_eq!(
        String::from_utf8(canonicalize(&value).unwrap()).unwrap(),
        "\"\\\"\\\\\\b\\f\\n\\r\\t\\u0000\\u001f\u{7f}/é€😂\u{2028}\""
    );
}

#[test]
fn writes_no_white_space_and_the_literals() {
    assert_eq!(
        canonical_text(" { \"b\" : [ true , false , null ] , \"a\" : { } } "),
        r#"{"a":{},"b":[true,false,null]}"#
    );
}

#[test]
fn sorts_member_names_by_utf16_code_units_not_utf8_bytes() {
    // U+1F602 is the surrogate pair D83D DE02 in UTF-16, which sorts before
    // U+FB33; in UTF-8 the order is the other way round.
    assert_eq!(
        canonical_text(r#"{"\ufb33":1,"\ud83d\ude02":2,"\uffff":3}"#),
        "{\"😂\":2,\"\u{fb33}\":1,\"\u{ffff}\":3}"
    );
}

#[test]
fn canonicalizes_an_object_without_wrapping_it_in_a_value() {
    let Value::Object(object) = parse(br#"{"b":[1],"a":"x"}"#).unwrap() else {
        panic!("not an object");
    };

    assert_eq!(
        canonicalize_object(&object).unwrap(),
        br#"{"a":"x","b":[1]}"#
    );
}

#[test]
fn the_text_form_is_the_canonical_bytes() {
    let value = trail_jcs::parse(r#"{"b":["é",1.5,null],"a":"\u0001"}"#.as_bytes()).unwrap();

    let text = trail_jcs::canonical_text(&value).unwrap();

    assert_eq!(text.as_bytes(), trail_jcs::canonicalize(&value).unwrap());
}
