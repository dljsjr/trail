use trail_base32::{decode, decode_u64};

#[test]
fn every_decode_error_says_what_is_wrong() {
    assert_eq!(
        decode::<1>("0i").unwrap_err().to_string(),
        "The character 'i' is not allowed. Use 0-9 and a-z, except i, l, o, and u."
    );
    assert_eq!(
        decode::<1>("000").unwrap_err().to_string(),
        "The text has 3 characters, not 2."
    );
    assert_eq!(
        decode::<1>("zx").unwrap_err().to_string(),
        "The last character is not valid."
    );
    assert_eq!(
        decode_u64("zzzzzzzzzzzzz").unwrap_err().to_string(),
        "The number is larger than 64 bits."
    );
}
