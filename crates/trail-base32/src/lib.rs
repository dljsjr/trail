//! The text form of ids and nonces: lowercase Crockford base32.

use data_encoding::Encoding;

// Use the same alphabet for byte strings and for left-padded counters.
macro_rules! crockford {
    ($symbols:literal) => {
        const CROCKFORD: Encoding = data_encoding_macro::new_encoding! { symbols: $symbols, };
        const SYMBOLS: &[u8] = $symbols.as_bytes();
    };
}

// Most significant bit first, zero padding bits, and no padding characters.
// The symbols are in ASCII order, so equal-length texts sort as their bytes do.
crockford!("0123456789abcdefghjkmnpqrstvwxyz");

/// Checks the alphabet only; unlike decoding, this accepts an incomplete final byte.
pub fn has_only_symbols(text: &str) -> bool {
    text.chars().all(|symbol| digit_value(symbol).is_ok())
}

pub fn encode(bytes: &[u8]) -> String {
    CROCKFORD.encode(bytes)
}

/// Appends the text form of `bytes` without a temporary string.
pub fn encode_append(bytes: &[u8], text: &mut String) {
    CROCKFORD.encode_append(bytes, text);
}

const U64_DIGITS: usize = 13;

/// Appends a number in base 32, padded on the left to 13 digits.
pub fn encode_u64_append(number: u64, text: &mut String) {
    for place in (0..U64_DIGITS).rev() {
        let digit = ((number >> (place * 5)) & 31) as usize;
        text.push(char::from(SYMBOLS[digit]));
    }
}

/// Reads a number written by `encode_u64_append`.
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
    let mut bytes = [0; N];
    CROCKFORD
        .decode_mut(text.as_bytes(), &mut bytes)
        .map_err(|_| {
            // Find the offending character only on refusal. If the alphabet was
            // right, the already length-checked text can only have bad padding.
            text.chars()
                .find_map(|symbol| digit_value(symbol).err())
                .unwrap_or(DecodeError::NonZeroPadding)
        })?;
    Ok(bytes)
}
