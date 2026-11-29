use trail_name::{InvalidName, Name, TypeName};

fn longest(length: usize) -> String {
    format!("a{}", "b".repeat(length - 1))
}

#[test]
fn a_name_is_a_lowercase_letter_then_lowercase_letters_digits_and_underscores() {
    for text in ["a", "title", "due_date", "x2", "a_", "a0_b1"] {
        assert_eq!(text.parse::<Name>().unwrap().as_str(), text);
        assert_eq!(text.parse::<TypeName>().unwrap().to_string(), text);
    }
}

#[test]
fn text_outside_the_grammar_is_not_a_name() {
    for text in [
        "", "Title", "1st", "_a", "a-b", "a b", "a.b", "é", "aé", "a\n", " a", "A",
    ] {
        assert_eq!(text.parse::<Name>(), Err(InvalidName), "{text:?}");
        assert_eq!(text.parse::<TypeName>(), Err(InvalidName), "{text:?}");
    }
}

#[test]
fn a_name_has_at_most_64_characters() {
    assert!(longest(64).parse::<Name>().is_ok());
    assert_eq!(longest(65).parse::<Name>(), Err(InvalidName));
}

#[test]
fn a_type_name_has_at_most_32_characters() {
    assert!(longest(32).parse::<TypeName>().is_ok());
    assert_eq!(longest(33).parse::<TypeName>(), Err(InvalidName));
}

#[test]
fn the_error_states_the_grammar() {
    assert_eq!(
        InvalidName.to_string(),
        "This is not a valid name. A name starts with a lowercase letter and has only lowercase letters, digits, and underscores. It has at most 64 characters, or 32 for a type name."
    );
}
