//! The text form of ids and nonces: lowercase Crockford base32 (storage spec 2.1).

use data_encoding::Encoding;

/// Most significant bit first, zero padding bits, and no padding characters.
/// The symbols are in ASCII order, so the string order of two texts of equal
/// length equals the order of their bytes.
const CROCKFORD: Encoding = data_encoding_macro::new_encoding! {
    symbols: "0123456789abcdefghjkmnpqrstvwxyz",
};

/// Checks the alphabet only; unlike decoding, this accepts an incomplete final byte.
pub fn has_only_symbols(text: &str) -> bool {
    text.chars().all(|symbol| digit_value(symbol).is_ok())
}

pub fn encode(bytes: &[u8]) -> String {
    CROCKFORD.encode(bytes)
}

const U64_DIGITS: usize = 13;

/// Writes a number in base 32, padded on the left to 13 digits.
pub fn encode_u64(number: u64) -> String {
    // 13 digits hold 65 bits, so they are the first 13 symbols of the number
    // placed one bit below the top of 128.
    let mut text = encode(&(u128::from(number) << 63).to_be_bytes());
    text.truncate(U64_DIGITS);
    text
}

/// Reads a number written by `encode_u64`.
pub fn decode_u64(text: &str) -> Result<u64, DecodeError> {
    check_length(text, U64_DIGITS)?;
    text.chars().try_fold(0_u64, |number, symbol| {
        let digit = digit_value(symbol)?;
        if number > u64::MAX >> 5 {
            return Err(DecodeError::NumberOverflow);
        }
        Ok((number << 5) | digit)
    })
}

fn check_length(text: &str, expected: usize) -> Result<(), DecodeError> {
    if text.len() == expected {
        Ok(())
    } else {
        Err(DecodeError::WrongLength {
            expected,
            found: text.len(),
        })
    }
}

fn digit_value(symbol: char) -> Result<u64, DecodeError> {
    u8::try_from(symbol)
        .ok()
        .and_then(|byte| CROCKFORD.interpret_byte(byte).is_symbol())
        .map(|value| value as u64)
        .ok_or(DecodeError::InvalidSymbol { symbol })
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    #[error(
        "The character `{}` isn't allowed (only 0–9 and a–z, except i, l, o, and u)",
        symbol.escape_debug()
    )]
    InvalidSymbol { symbol: char },
    #[error("The value has {found} characters instead of {expected}")]
    WrongLength { expected: usize, found: usize },
    #[error("The last character isn't valid")]
    NonZeroPadding,
    #[error("The number doesn't fit in 64 bits")]
    NumberOverflow,
}

/// Reads exactly `N` bytes from their text form, strictly: only symbols of the
/// alphabet, exactly the length that `N` bytes encode to, and zero padding bits.
pub fn decode<const N: usize>(text: &str) -> Result<[u8; N], DecodeError> {
    check_length(text, CROCKFORD.encode_len(N))?;
    for symbol in text.chars() {
        digit_value(symbol)?;
    }
    let mut bytes = [0; N];
    // The length of `bytes` fits the checked length of the text, and with every
    // symbol known, only the padding bits can still be wrong.
    CROCKFORD
        .decode_mut(text.as_bytes(), &mut bytes)
        .map_err(|_| DecodeError::NonZeroPadding)?;
    Ok(bytes)
}
