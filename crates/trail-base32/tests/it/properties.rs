use hegel::{TestCase, generators as gs};
use trail_base32::{decode, decode_u64, encode, encode_u64_append};

#[hegel::test]
fn padded_numerals_round_trip_and_sort_by_value(tc: TestCase) {
    let a = tc.draw(gs::integers::<u64>());
    let b = tc.draw(gs::integers::<u64>());
    let mut left = String::new();
    let mut right = String::new();
    encode_u64_append(a, &mut left);
    encode_u64_append(b, &mut right);

    assert_eq!(left.len(), 13);
    assert_eq!(decode_u64(&left), Ok(a));
    assert_eq!(left.cmp(&right), a.cmp(&b));
}

#[hegel::test]
fn decode_inverts_encode_for_a_hash(tc: TestCase) {
    let bytes: [u8; 32] = tc.draw(gs::arrays(gs::integers::<u8>()));
    let text = encode(&bytes);

    assert_eq!(text.len(), 52);
    assert_eq!(decode::<32>(&text), Ok(bytes));
}

#[hegel::test]
fn decode_inverts_encode_for_a_nonce(tc: TestCase) {
    let bytes: [u8; 16] = tc.draw(gs::arrays(gs::integers::<u8>()));
    let text = encode(&bytes);

    assert_eq!(text.len(), 26);
    assert_eq!(decode::<16>(&text), Ok(bytes));
}

#[hegel::test]
fn string_order_of_equal_lengths_is_byte_order(tc: TestCase) {
    let a: [u8; 32] = tc.draw(gs::arrays(gs::integers::<u8>()));
    let b: [u8; 32] = tc.draw(gs::arrays(gs::integers::<u8>()));

    assert_eq!(encode(&a).cmp(&encode(&b)), a.cmp(&b));
}

#[hegel::test]
fn flipping_a_padding_bit_is_rejected(tc: TestCase) {
    let bytes: [u8; 32] = tc.draw(gs::arrays(gs::integers::<u8>()));
    let bit = tc.draw(gs::integers::<u8>().max_value(3));
    let mut text = encode(&bytes).into_bytes();
    let last = text.last_mut().unwrap();
    let alphabet = b"0123456789abcdefghjkmnpqrstvwxyz";
    let value = alphabet.iter().position(|s| s == last).unwrap();
    *last = alphabet[value ^ (1 << bit)];
    let text = String::from_utf8(text).unwrap();

    assert_eq!(
        decode::<32>(&text),
        Err(trail_base32::DecodeError::NonZeroPadding)
    );
}
