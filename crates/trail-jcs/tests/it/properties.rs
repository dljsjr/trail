use hegel::{Generator, PrintableGenerator, TestCase, generators as gs};
use trail_jcs::{Error, Number, Object, Value, canonicalize, parse, parse_canonical};

fn text() -> impl PrintableGenerator<String> {
    gs::text().exclude_categories(&["C"]).max_size(32)
}

fn value() -> impl PrintableGenerator<Value> {
    let leaf = hegel::one_of!(
        gs::just(Value::Null),
        gs::booleans().map(Value::Bool),
        gs::floats::<f64>()
            .allow_nan(false)
            .allow_infinity(false)
            .map(|n| Value::Number(Number::new(n).unwrap())),
        gs::integers::<u64>()
            .max_value((1 << 53) - 1)
            .map(|n| Value::Number(Number::from_safe_integer(n).unwrap())),
        text().map(Value::String),
    );
    gs::recursive(leaf, |inner| {
        hegel::one_of!(
            gs::vecs(inner.clone()).max_size(5).map(Value::Array),
            gs::btree_maps(text(), inner)
                .max_size(5)
                .map(|members| Value::Object(Object::from(members))),
        )
    })
    .max_depth(4)
    .max_leaves(5usize.pow(4))
}

fn parse_then_compare(input: &[u8]) -> Result<Value, Error> {
    let value = parse(input)?;
    if canonicalize(&value)? != input {
        return Err(Error::NotCanonical);
    }
    Ok(value)
}

#[hegel::test]
fn canonical_parse_matches_a_parse_and_byte_comparison(tc: TestCase) {
    let value = tc.draw(value());
    let canonical = canonicalize(&value).unwrap();
    assert_eq!(parse_canonical(&canonical), parse_then_compare(&canonical));

    let nested = std::str::from_utf8(&canonical).unwrap();
    let mutations = [
        ("0", "-0"),
        ("0", "1e-400"),
        ("1", "1.0"),
        ("100", "1e2"),
        ("1e+30", "1E+30"),
        ("9007199254740992", "9007199254740993"),
        ("5e-324", "4e-324"),
        ("1.7976931348623157e+308", "1e+309"),
        (r#""A""#, r#""\u0041""#),
        (r#""/""#, r#""\/""#),
        (r#""\n""#, r#""\u000a""#),
        (r#""\u001f""#, r#""\u001F""#),
        (r#""😀""#, r#""\ud83d\ude00""#),
        (r#""😀""#, r#""\ud83d""#),
        (r#"{"a":0,"b":1}"#, r#"{"b":1,"a":0}"#),
        ("{\"😀\":0,\"\u{e000}\":1}", "{\"\u{e000}\":1,\"😀\":0}"),
        (r#"{"a":0}"#, r#"{"\u0061":0}"#),
        (r#"{"a":0}"#, r#"{"a":0,"\u0061":0}"#),
        (r#"{"a":0}"#, r#"{"a" :0}"#),
        ("[null]", "[null ]"),
        ("[null]", "[null,]"),
    ];
    for (original, altered) in mutations {
        for fragment in [original, altered] {
            let document = format!("[{nested},{fragment}]");
            assert_eq!(
                parse_canonical(document.as_bytes()),
                parse_then_compare(document.as_bytes()),
                "{document}"
            );
        }
    }

    let bytes = tc.draw(gs::vecs(gs::integers::<u8>()).max_size(48));
    assert_eq!(parse_canonical(&bytes), parse_then_compare(&bytes));
}

#[hegel::test]
fn parsing_canonical_bytes_gives_back_the_value(tc: TestCase) {
    let value = tc.draw(value());
    let bytes = canonicalize(&value).unwrap();

    assert_eq!(parse_canonical(&bytes), Ok(value));
}

#[hegel::test]
fn canonical_bytes_are_stable_under_parse_and_canonicalize(tc: TestCase) {
    let value = tc.draw(value());
    let bytes = canonicalize(&value).unwrap();

    assert_eq!(canonicalize(&parse(&bytes).unwrap()).unwrap(), bytes);
}

#[hegel::test]
fn canonical_bytes_hold_no_line_feed(tc: TestCase) {
    let value = tc.draw(value());

    assert!(!canonicalize(&value).unwrap().contains(&b'\n'));
}
