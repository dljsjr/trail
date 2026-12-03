use trail_object_id::ObjectId;

#[test]
fn full_hex_text_preserves_every_byte_including_leading_zeroes() {
    let hex = "000102030405060708090a0b0c0d0e0f101112ff";
    let bytes = [
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 255,
    ];

    let id = hex.parse::<ObjectId>().unwrap();

    assert_eq!(id.into_bytes(), bytes);
    assert_eq!(ObjectId::from(bytes).to_string(), hex);
}

#[test]
fn rejects_uppercase_hex_digits() {
    assert!(
        "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"
            .to_uppercase()
            .parse::<ObjectId>()
            .is_err()
    );
}

#[test]
fn rejects_abbreviations_other_hash_lengths_and_non_hex_digits() {
    for bad in ["a".repeat(39), "a".repeat(64), "g".repeat(40)] {
        assert!(bad.parse::<ObjectId>().is_err(), "accepted {bad}");
    }
}
