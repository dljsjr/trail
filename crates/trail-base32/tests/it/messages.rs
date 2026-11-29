use trail_base32::{decode, decode_u64};

#[test]
fn every_decode_error_says_what_is_wrong() {
    assert_eq!(
        decode::<1>("0i").unwrap_err().to_string(),
        "The character 'i' is not allowed. Use the digits 0 to 9 and the lowercase letters a to z, except i, l, o, and u."
    );
    assert_eq!(
        decode::<1>("000").unwrap_err().to_string(),
        "The text has 3 characters. It must have 2."
    );
    assert_eq!(
        decode::<1>("zx").unwrap_err().to_string(),
        "The last character is not the one that Trail writes for this value."
    );
    assert_eq!(
        decode_u64("zzzzzzzzzzzzz").unwrap_err().to_string(),
        "The number is larger than 64 bits."
    );
}
