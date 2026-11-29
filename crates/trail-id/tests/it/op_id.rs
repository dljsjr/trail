use trail_id::OpId;

#[test]
fn an_operation_id_is_the_tagged_blake3_hash_of_the_canonical_bytes() {
    let canonical = br#"{"v":1}"#;
    let tagged = [b"trail-op/1\n".as_slice(), canonical].concat();
    let expected = trail_base32::encode(blake3::hash(&tagged).as_bytes());

    assert_eq!(OpId::of(canonical).to_string(), expected);
}

#[test]
fn an_operation_id_has_52_symbols() {
    assert_eq!(OpId::of(b"{}").to_string().len(), 52);
}

#[test]
fn parsing_the_text_form_gives_back_the_id() {
    let id = OpId::of(b"{}");

    assert_eq!(id.to_string().parse::<OpId>().unwrap(), id);
}

#[test]
fn parsing_rejects_a_text_that_is_not_a_stored_id() {
    let text = OpId::of(b"{}").to_string();
    let last = text.chars().last().unwrap();
    let altered_padding = format!("{}{}", &text[..51], if last == 'z' { 'y' } else { 'z' });
    let bad = [
        text[1..].to_owned(),
        format!("{text}0"),
        text.to_uppercase(),
        text.replace(&text[..1], "u"),
        altered_padding,
        String::new(),
    ];
    for text in bad {
        assert!(text.parse::<OpId>().is_err(), "{text:?}");
    }
}

#[test]
fn a_parse_error_names_its_cause_only_as_its_source() {
    use std::error::Error;

    let error = "k3x9".parse::<OpId>().unwrap_err();

    assert_eq!(error.to_string(), "This is not a valid ID.");
    assert!(error.source().is_some());
}
