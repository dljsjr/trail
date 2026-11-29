//! The text form of ids and nonces: lowercase Crockford base32 (storage spec 2.1).

/// In ASCII order, so the string order of two texts of equal length equals the
/// order of their bytes.
const ALPHABET: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";

/// Checks the alphabet only; unlike decoding, this accepts an incomplete final byte.
pub fn has_only_symbols(text: &str) -> bool {
    text.bytes().all(|byte| ALPHABET.contains(&byte))
}

/// Writes `bytes` as base32 symbols: groups of 5 bits from the most
/// significant bit, the last group padded with zero bits, no padding characters.
pub fn encode(bytes: &[u8]) -> String {
    let mut text = String::with_capacity((bytes.len() * 8).div_ceil(5));
    let mut buffer: u16 = 0;
    let mut buffered_bits = 0;
    for &byte in bytes {
        buffer = (buffer << 8) | u16::from(byte);
        buffered_bits += 8;
        while buffered_bits >= 5 {
            buffered_bits -= 5;
            text.push(symbol((buffer >> buffered_bits) & 31));
        }
    }
    if buffered_bits > 0 {
        text.push(symbol((buffer << (5 - buffered_bits)) & 31));
    }
    text
}

const U64_DIGITS: usize = 13;

/// Writes a number in base 32, padded on the left to 13 digits.
pub fn encode_u64(number: u64) -> String {
    (0..U64_DIGITS)
        .rev()
        .map(|i| symbol(((number >> (i * 5)) & 31) as u16))
        .collect()
}

/// Reads a number written by `encode_u64`.
pub fn decode_u64(text: &str) -> Result<u64, DecodeError> {
    if text.len() != U64_DIGITS {
        return Err(DecodeError::WrongLength {
            expected: U64_DIGITS,
            found: text.len(),
        });
    }
    text.chars().try_fold(0_u64, |number, digit| {
        let digit = digit_value(digit)?;
        if number > u64::MAX >> 5 {
            return Err(DecodeError::NumberOverflow);
        }
        Ok((number << 5) | digit as u64)
    })
}

fn digit_value(symbol: char) -> Result<u16, DecodeError> {
    ALPHABET
        .iter()
        .position(|&s| char::from(s) == symbol)
        .map(|value| value as u16)
        .ok_or(DecodeError::InvalidSymbol { symbol })
}

fn symbol(value: u16) -> char {
    char::from(ALPHABET[usize::from(value)])
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    #[error(
        "The character {symbol:?} is not allowed. Use the digits 0 to 9 and the lowercase letters a to z, except i, l, o, and u."
    )]
    InvalidSymbol { symbol: char },
    #[error("The text has {found} characters. It must have {expected}.")]
    WrongLength { expected: usize, found: usize },
    #[error("The last character is not the one that Trail writes for this value.")]
    NonZeroPadding,
    #[error("The number is larger than 64 bits.")]
    NumberOverflow,
}

/// Reads exactly `N` bytes from their text form, strictly: only symbols of the
/// alphabet, exactly the length that `N` bytes encode to, and zero padding bits.
pub fn decode<const N: usize>(text: &str) -> Result<[u8; N], DecodeError> {
    let expected = (N * 8).div_ceil(5);
    if text.len() != expected {
        return Err(DecodeError::WrongLength {
            expected,
            found: text.len(),
        });
    }
    let mut bytes = [0; N];
    let mut written = 0;
    let mut buffer: u16 = 0;
    let mut buffered_bits = 0;
    for symbol in text.chars() {
        buffer = (buffer << 5) | digit_value(symbol)?;
        buffered_bits += 5;
        if buffered_bits >= 8 {
            buffered_bits -= 8;
            bytes[written] = (buffer >> buffered_bits) as u8;
            written += 1;
        }
    }
    if buffer & ((1 << buffered_bits) - 1) != 0 {
        return Err(DecodeError::NonZeroPadding);
    }
    Ok(bytes)
}
