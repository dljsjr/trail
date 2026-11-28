use proptest::prelude::*;
use trail_base32::{decode, encode};

proptest! {
    #[test]
    fn decode_inverts_encode_for_a_hash(bytes in any::<[u8; 32]>()) {
        let text = encode(&bytes);
        prop_assert_eq!(text.len(), 52);
        prop_assert_eq!(decode::<32>(&text), Ok(bytes));
    }

    #[test]
    fn decode_inverts_encode_for_a_nonce(bytes in any::<[u8; 16]>()) {
        let text = encode(&bytes);
        prop_assert_eq!(text.len(), 26);
        prop_assert_eq!(decode::<16>(&text), Ok(bytes));
    }

    #[test]
    fn string_order_of_equal_lengths_is_byte_order(a in any::<[u8; 32]>(), b in any::<[u8; 32]>()) {
        prop_assert_eq!(encode(&a).cmp(&encode(&b)), a.cmp(&b));
    }

    #[test]
    fn flipping_a_padding_bit_is_rejected(bytes in any::<[u8; 32]>(), bit in 0..4u8) {
        let mut text = encode(&bytes).into_bytes();
        let last = text.last_mut().unwrap();
        let alphabet = b"0123456789abcdefghjkmnpqrstvwxyz";
        let value = alphabet.iter().position(|s| s == last).unwrap();
        *last = alphabet[value ^ (1 << bit)];
        let text = String::from_utf8(text).unwrap();
        prop_assert_eq!(decode::<32>(&text), Err(trail_base32::DecodeError::NonZeroPadding));
    }
}
