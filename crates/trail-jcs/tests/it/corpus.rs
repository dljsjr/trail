//! The conformance corpus of cyberphone/json-canonicalization; the commit is in
//! `tests/fixtures/cyberphone/SOURCE.md`.

use std::fs;
use std::path::PathBuf;

use trail_jcs::{canonicalize, parse};

fn fixture(directory: &str, name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/cyberphone")
        .join(directory)
        .join(name);
    fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

const NAMES: [&str; 6] = [
    "arrays.json",
    "french.json",
    "structures.json",
    "unicode.json",
    "values.json",
    "weird.json",
];

#[test]
fn canonicalizing_each_input_gives_the_published_output() {
    for name in NAMES {
        let value = parse(&fixture("input", name)).unwrap();

        assert_eq!(
            canonicalize(&value).unwrap(),
            fixture("output", name),
            "{name}"
        );
    }
}
