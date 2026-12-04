use trail_jcs::{Error, Value, parse_canonical};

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
