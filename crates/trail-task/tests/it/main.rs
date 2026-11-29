mod draft;
mod edit;
mod messages;

use trail_task::{Body, Error, Title};

#[test]
fn body_preserves_empty_and_multiline_text_but_refuses_cr() {
    for text in ["", "α\nβ\n"] {
        assert_eq!(text.parse::<Body>().unwrap().as_str(), text);
    }
    assert_eq!("α\r\nβ".parse::<Body>(), Err(Error::Body));
}

#[test]
fn task_title_preserves_text_and_requires_one_nonempty_line() {
    assert_eq!("Café".parse::<Title>().unwrap().as_str(), "Café");
    for invalid in ["", "two\nlines", "carriage\rreturn"] {
        assert!(invalid.parse::<Title>().is_err());
    }
}
