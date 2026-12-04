use trail_id::OpId;
use trail_prolly::ChunkName;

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
        "The history part name has no `-` separator"
    );
    assert_eq!(
        counter.to_string(),
        "The counter in the history part name isn't valid"
    );
    assert_eq!(
        prefix.to_string(),
        "The ID prefix in the history part name isn't valid"
    );
}
