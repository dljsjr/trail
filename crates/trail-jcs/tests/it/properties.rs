use proptest::prelude::*;
use trail_jcs::{Number, Object, Value, canonicalize, parse, parse_canonical};

fn value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<f64>()
            .prop_filter_map("finite", Number::new)
            .prop_map(Value::Number),
        (0..=(1u64 << 53) - 1).prop_map(|n| Value::Number(Number::from_safe_integer(n).unwrap())),
        any::<String>().prop_map(Value::String),
    ];
    leaf.prop_recursive(4, 48, 6, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..6).prop_map(Value::Array),
            prop::collection::btree_map(any::<String>(), inner, 0..6)
                .prop_map(|members| Value::Object(Object::new(members).unwrap())),
        ]
    })
}

proptest! {
    #[test]
    fn parsing_canonical_bytes_gives_back_the_value(value in value()) {
        let bytes = canonicalize(&value).unwrap();

        prop_assert_eq!(parse_canonical(&bytes), Ok(value));
    }

    #[test]
    fn canonical_bytes_are_stable_under_parse_and_canonicalize(value in value()) {
        let bytes = canonicalize(&value).unwrap();

        prop_assert_eq!(canonicalize(&parse(&bytes).unwrap()).unwrap(), bytes);
    }

    #[test]
    fn canonical_bytes_hold_no_line_feed(value in value()) {
        prop_assert!(!canonicalize(&value).unwrap().contains(&b'\n'));
    }
}
