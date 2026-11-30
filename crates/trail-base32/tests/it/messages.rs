use trail_base32::{decode, decode_u64};

#[test]
fn every_decode_error_says_what_is_wrong() {
    assert_eq!(
        decode::<1>("0i").unwrap_err().to_string(),
        "The character `i` isn't allowed (only 0–9 and a–z, except i, l, o, and u)"
    );
    assert_eq!(
        decode::<1>("000").unwrap_err().to_string(),
        "The value has 3 characters instead of 2"
    );
    assert_eq!(
        decode::<1>("zx").unwrap_err().to_string(),
        "The last character isn't valid"
    );
    assert_eq!(
        decode_u64("zzzzzzzzzzzzz").unwrap_err().to_string(),
        "The number doesn't fit in 64 bits"
    );
}

#[test]
fn a_control_character_is_shown_escaped() {
    assert_eq!(
        decode::<1>("0\n").unwrap_err().to_string(),
        "The character `\\n` isn't allowed (only 0–9 and a–z, except i, l, o, and u)"
    );
}
