use trail_output::Format;

#[test]
fn parses_text_and_json_ignoring_case() {
    assert_eq!("text".parse(), Ok(Format::Text));
    assert_eq!("JSON".parse(), Ok(Format::Json));
}

#[test]
fn names_the_accepted_formats_for_an_unknown_one() {
    let error = "toon".parse::<Format>().unwrap_err();

    assert_eq!(
        error.to_string(),
        "\"toon\" is not an output format. Use one of: text, json."
    );
}

#[test]
fn reports_the_repository_that_init_prepared() {
    let path = std::path::Path::new("/work/repo/.git");

    assert_eq!(
        Format::Text.initialized(path),
        "Trail is set up in /work/repo/.git"
    );
    assert_eq!(
        Format::Json.initialized(path),
        r#"{"path":"/work/repo/.git"}"#
    );
}
