use hegel::{Generator, PrintableGenerator, TestCase, generators as gs};
use trail_jcs::{Number, Object, Value, canonicalize, parse, parse_canonical};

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
