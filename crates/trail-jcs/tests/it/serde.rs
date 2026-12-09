use ::serde::Deserialize;
use trail_jcs::{Error, Value, parse_canonical};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Named<'a> {
    name: &'a str,
}

#[test]
fn a_wire_struct_borrows_decoded_text_from_the_checked_object() {
    let Value::Object(object) = parse_canonical(br#"{"name":"A\nB"}"#).unwrap() else {
        panic!("the fixture is a JSON object");
    };

    let wire: Named<'_> = object.deserialize_as().unwrap();

    assert_eq!(wire.name, "A\nB");
    let original = object.get("name").unwrap().as_str().unwrap();
    assert_eq!(wire.name.as_ptr(), original.as_ptr());
}

#[test]
fn a_wire_counter_stays_an_integer_even_past_the_safe_range() {
    #[derive(Deserialize)]
    struct Counter {
        counter: u64,
    }
    let Value::Object(object) = parse_canonical(br#"{"counter":9007199254740992}"#).unwrap() else {
        panic!("the fixture is a JSON object");
    };

    let wire: Counter = object.deserialize_as().unwrap();

    assert_eq!(wire.counter, 1 << 53);
}

#[test]
fn serde_value_preserves_binary64_and_canonical_object_order() {
    let value = serde_json::from_str::<Value>(r#"{"z":1,"a":[true,9007199254740992]}"#).unwrap();
    assert_eq!(
        trail_jcs::canonicalize(&value).unwrap(),
        br#"{"a":[true,9007199254740992],"z":1}"#
    );
}

#[test]
fn serde_value_rejects_decoded_duplicate_keys_even_inside_an_array() {
    let error =
        serde_json::from_str::<Value>(r#"[{"group":{"x":null,"\u0078":true}}]"#).unwrap_err();
    assert!(
        error.to_string().contains("Key `x` appears twice"),
        "{error}"
    );
}

#[test]
fn a_canonical_field_value_cannot_hide_a_rounded_integer() {
    assert_eq!(
        parse_canonical(br#"{"field":9007199254740993}"#),
        Err(Error::NotCanonical)
    );
}
