use trail_base32::{DecodeError, decode, encode};

#[test]
fn decodes_what_encode_wrote() {
    let bytes = [0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0];
    assert_eq!(decode::<8>(&encode(&bytes)), Ok(bytes));
}

#[test]
fn rejects_a_symbol_outside_the_alphabet() {
    for text in ["0i", "0l", "0o", "0u", "0-", "0 ", "é0"] {
        assert!(decode::<1>(text).is_err(), "{text:?}");
    }
}

#[test]
fn names_a_rejected_character_of_several_bytes_whole() {
    assert_eq!(
        decode::<2>("0é0"),
        Err(DecodeError::InvalidSymbol { symbol: 'é' })
    );
}

#[test]
fn rejects_uppercase_symbols() {
    assert_eq!(
        decode::<1>("ZW"),
        Err(DecodeError::InvalidSymbol { symbol: 'Z' })
    );
}

#[test]
fn rejects_text_of_the_wrong_length() {
    assert_eq!(
        decode::<2>("000"),
        Err(DecodeError::WrongLength {
            expected: 4,
            found: 3
        })
    );
    assert_eq!(
        decode::<2>("00000"),
        Err(DecodeError::WrongLength {
            expected: 4,
            found: 5
        })
    );
}

#[test]
fn rejects_padding_bits_that_are_not_zero() {
    assert_eq!(decode::<1>("zx"), Err(DecodeError::NonZeroPadding));
    assert_eq!(decode::<1>("zw"), Ok([0xff]));
}
