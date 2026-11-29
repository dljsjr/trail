use trail_chunking::{ChunkName, ends_after};
use trail_id::OpId;

#[test]
fn cuts_at_the_format_bounds_and_uses_a_big_endian_draw() {
    let low: OpId = "0000008000000000000000000000000000000000000000000000"
        .parse()
        .unwrap();
    let high: OpId = "g000000000000000000000000000000000000000000000000000"
        .parse()
        .unwrap();
    assert!(!ends_after(low, 8_191));
    assert!(!ends_after(low, 8_192));
    assert!(ends_after(low, 8_193));
    assert!(!ends_after(high, 36_864)); // draw equals the halfway threshold
    assert!(ends_after(high, 36_865));
    let max: OpId = "zzzzzzr000000000000000000000000000000000000000000000"
        .parse()
        .unwrap();
    assert!(!ends_after(max, 65_535));
    assert!(ends_after(max, 65_536));
    assert!(ends_after(max, usize::MAX));
}

#[test]
fn names_encode_lamport_as_digits_and_the_first_eighty_id_bits_as_a_prefix() {
    let id: OpId = "k3x9qa7bd2mfrt0ezzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzg"
        .parse()
        .unwrap();
    let expected = "000000000002a-k3x9qa7bd2mfrt0e";
    let name = ChunkName::new(74, id);
    assert_eq!(name.as_str(), expected);
    assert_eq!(expected.parse::<ChunkName>(), Ok(name));
    assert_eq!(
        ChunkName::new(u64::MAX, id).as_str(),
        "fzzzzzzzzzzzz-k3x9qa7bd2mfrt0e"
    );
    for invalid in [
        "g000000000000-k3x9qa7bd2mfrt0e",
        "000000000002A-k3x9qa7bd2mfrt0e",
        "000000000002a-K3x9qa7bd2mfrt0e",
        "000000000002a_k3x9qa7bd2mfrt0e",
        "00000000002a-k3x9qa7bd2mfrt0e0",
        "000000000002a-k3x9qa7bd2mfrt0",
        "000000000002é-k3x9qa7bd2mfrt0e",
    ] {
        assert!(invalid.parse::<ChunkName>().is_err(), "{invalid}");
    }
}

#[test]
fn a_bad_chunk_name_says_which_part_is_wrong() {
    let separator = "abc".parse::<ChunkName>().unwrap_err();
    let counter = "!!!!!!!!!!!!!-0000000000000000"
        .parse::<ChunkName>()
        .unwrap_err();
    let prefix = "0000000000000-!".parse::<ChunkName>().unwrap_err();

    assert_eq!(
        separator.to_string(),
        "The name of a history part has no separator."
    );
    assert_eq!(
        counter.to_string(),
        "The counter in the name of a history part is not valid."
    );
    assert_eq!(
        prefix.to_string(),
        "The ID prefix in the name of a history part is not valid."
    );
}
