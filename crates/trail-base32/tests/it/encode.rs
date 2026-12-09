use trail_base32::encode;

#[test]
fn encodes_five_bytes_as_eight_symbols() {
    assert_eq!(encode(&[0xff; 5]), "zzzzzzzz");
}

#[test]
fn pads_the_last_group_with_zero_bits_and_writes_no_padding_characters() {
    assert_eq!(encode(&[0xff]), "zw");
    assert_eq!(encode(&[0x00]), "00");
}

#[test]
fn a_counter_and_prefix_append_their_exact_spelling() {
    let mut text = "history/".to_owned();
    trail_base32::encode_u64_append(u64::MAX, &mut text);
    text.push('-');
    trail_base32::encode_append(&[0xff; 10], &mut text);
    assert_eq!(text, "history/fzzzzzzzzzzzz-zzzzzzzzzzzzzzzz");
}

#[test]
fn encodes_no_bytes_as_the_empty_string() {
    assert_eq!(encode(&[]), "");
}

#[test]
fn uses_the_crockford_alphabet_in_order() {
    let bytes = [
        0x00, 0x44, 0x32, 0x14, 0xc7, 0x42, 0x54, 0xb6, 0x35, 0xcf, 0x84, 0x65, 0x3a, 0x56, 0xd7,
        0xc6, 0x75, 0xbe, 0x77, 0xdf,
    ];
    assert_eq!(encode(&bytes), "0123456789abcdefghjkmnpqrstvwxyz");
}
