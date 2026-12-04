use trail_file_manifest::{DecodeError, Manifest};

use crate::manifest;

#[test]
fn a_record_reads_back_as_written() {
    let record = manifest();

    assert_eq!(Manifest::decode(&record.encode()), Ok(record));
}

#[test]
fn encoding_is_deterministic_and_starts_with_the_header() {
    let bytes = manifest().encode();

    assert_eq!(bytes, manifest().encode());
    assert!(bytes.starts_with(b"trail-render-record 1\n{"));
    assert!(bytes.ends_with(b"}\n"));
}

#[test]
fn a_time_in_nanoseconds_survives_beyond_the_range_of_a_json_number() {
    let mut record = manifest();
    record
        .files
        .values_mut()
        .for_each(|entry| entry.mtime_ns = (1 << 100) + 7);

    assert_eq!(Manifest::decode(&record.encode()), Ok(record));
}

#[test]
fn a_record_of_a_newer_format_names_its_version() {
    let bytes = manifest().encode();
    let newer = [b"trail-render-record 4\n".as_slice(), &bytes[22..]].concat();

    assert_eq!(Manifest::decode(&newer), Err(DecodeError::NewerVersion(4)));
}

#[test]
fn bytes_without_the_header_are_refused() {
    for bytes in [
        &b""[..],
        b"{}\n",
        b"trail-render-record\n{}\n",
        b"trail-render-record x\n{}\n",
    ] {
        assert_eq!(
            Manifest::decode(bytes),
            Err(DecodeError::NoHeader),
            "{bytes:?}"
        );
    }
}

#[test]
fn bytes_that_are_not_canonical_json_are_refused() {
    let canonical = manifest().encode();
    let spaced =
        String::from_utf8(canonical.clone())
            .unwrap()
            .replacen("{\"files\"", "{ \"files\"", 1);

    assert!(matches!(
        Manifest::decode(spaced.as_bytes()),
        Err(DecodeError::NotCanonical(_))
    ));
    assert!(matches!(
        Manifest::decode(&canonical[..canonical.len() - 3]),
        Err(DecodeError::NotCanonical(_))
    ));
}

fn damaged(replace: (&str, &str)) -> DecodeError {
    damaged_record(manifest(), replace)
}

fn damaged_record(record: Manifest, replace: (&str, &str)) -> DecodeError {
    let text = String::from_utf8(record.encode()).unwrap();
    assert!(text.contains(replace.0), "{text}");
    Manifest::decode(text.replacen(replace.0, replace.1, 1).as_bytes()).unwrap_err()
}

#[test]
fn malformed_git_tip_text_is_refused_when_the_manifest_is_decoded() {
    let recorded = format!(r#""tasks":"{}""#, "a".repeat(40));
    for invalid in [
        "not a Git object ID".to_owned(),
        "A".repeat(40),
        "a".repeat(64),
    ] {
        let replacement = format!(r#""tasks":"{invalid}""#);
        assert_eq!(
            damaged((&recorded, &replacement)),
            DecodeError::Member("tasks")
        );
    }
}

#[test]
fn a_member_with_the_wrong_form_is_refused() {
    assert_eq!(
        damaged(("\"racy\":true", "\"racy\":1")),
        DecodeError::Member("racy")
    );
    assert_eq!(
        damaged(("\"size\":3", "\"size\":-3")),
        DecodeError::Member("size")
    );
    assert_eq!(
        damaged(("\"size\":3", "\"size\":3.5")),
        DecodeError::Member("size")
    );
    assert_eq!(
        damaged(("\"mtime_ns\":\"1795737600123456789\"", "\"mtime_ns\":\"x\"")),
        DecodeError::Member("mtime_ns")
    );
    assert_eq!(
        damaged(("\"projects\":null,", "\"projects\":5,")),
        DecodeError::Member("projects")
    );
    let no_intent = Manifest {
        intent: None,
        ..manifest()
    };
    assert_eq!(
        damaged_record(no_intent, ("\"intent\":null", "\"intent\":[]")),
        DecodeError::Member("intent")
    );
}

#[test]
fn a_missing_member_or_an_unknown_one_is_refused() {
    assert_eq!(
        damaged(("\"files\":[", "\"fyles\":[")),
        DecodeError::Member("files")
    );
    let text = String::from_utf8(manifest().encode()).unwrap();
    let unknown = text.replacen("}\n", ",\"zzz\":0}\n", 1);
    assert_eq!(
        Manifest::decode(unknown.as_bytes()),
        Err(DecodeError::Member("record"))
    );
    let file_with_unknown = text.replacen("\"racy\":true,", "\"racy\":true,\"rbc\":1,", 1);
    assert_eq!(
        Manifest::decode(file_with_unknown.as_bytes()),
        Err(DecodeError::Member("files"))
    );
}

#[test]
fn a_hash_or_an_id_that_does_not_parse_is_refused() {
    let hash = manifest().files["APP/APP-abcd.md"].hash.to_string();
    assert_eq!(damaged((&hash, "xyz")), DecodeError::Member("hash"));
    let entity = crate::id("b").to_string();
    assert_eq!(damaged((&entity, "xyz")), DecodeError::Member("entity"));
}

#[test]
fn a_path_that_occurs_twice_is_refused() {
    assert_eq!(
        damaged(("\"APP/PROJECT.md\"", "\"APP/APP-abcd.md\"")),
        DecodeError::Member("files")
    );
}

#[test]
fn each_decode_error_says_what_is_wrong_with_the_record() {
    let cases = [
        (DecodeError::NoHeader, "The file has no header"),
        (
            DecodeError::NewerVersion(2),
            "The record was written by a newer version of Trail (format 2)",
        ),
        (
            DecodeError::NotCanonical(trail_jcs::Error::NotCanonical),
            "The record isn't in the form Trail writes",
        ),
        (
            DecodeError::Member("size"),
            "Key `size` in the record is missing or malformed",
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}
