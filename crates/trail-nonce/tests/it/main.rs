use std::collections::HashSet;

use trail_nonce::Nonce;

#[test]
fn a_nonce_is_26_symbols() {
    assert_eq!(Nonce::generate().to_string().len(), 26);
}

#[test]
fn generated_nonces_differ() {
    let nonces: HashSet<_> = (0..1000).map(|_| Nonce::generate()).collect();

    assert_eq!(nonces.len(), 1000);
}

#[test]
fn parsing_the_text_form_gives_back_the_nonce() {
    let nonce = Nonce::generate();

    assert_eq!(nonce.to_string().parse::<Nonce>().unwrap(), nonce);
}

#[test]
fn parsing_rejects_a_text_that_is_not_a_stored_nonce() {
    let text = Nonce::generate().to_string();
    for bad in [&text[1..], &format!("{text}0"), &text.to_uppercase(), ""] {
        assert!(bad.parse::<Nonce>().is_err(), "{bad:?}");
    }
}
