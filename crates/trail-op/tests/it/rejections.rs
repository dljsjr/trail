use trail_jcs::Error as JsonError;
use trail_op::{Error, OpKind, Record};

use crate::support::{Members, id};

fn wrong_form(member: &'static str, expected: &'static str) -> Error {
    Error::WrongForm { member, expected }
}

const INTEGER: &str = "a whole number from 0 to 2^53 - 1";
const AN_ID: &str = "an ID";
const IDS: &str = "an array of IDs";

#[track_caller]
fn assert_rejects(members: Members, expected: Error) {
    assert_eq!(Record::parse(&members.bytes()).unwrap_err(), expected);
}

#[track_caller]
fn assert_wire_error(members: Members, expected: &str) {
    let Err(Error::Json(JsonError::Decode(source))) = Record::parse(&members.bytes()) else {
        panic!("expected an invalid envelope");
    };
    assert!(source.to_string().contains(expected), "{source}");
}

fn set_field(members: Members) -> Members {
    members
        .without("author")
        .set("author", format!(r#""{}""#, id(1)))
        .set("op", r#""set_field""#)
        .set("entity", format!(r#""{}""#, id(3)))
        .set("payload", r#"{"field":"title","value":"x"}"#)
}

fn merge_made(members: Members) -> Members {
    set_field(members)
        .without("author")
        .without("nonce")
        .set("source", r#""merge""#)
}

#[test]
fn rejects_a_record_that_is_not_an_object() {
    for text in ["[]", "1", "null", r#""x""#] {
        assert_eq!(
            Record::parse(text.as_bytes()),
            Err(Error::NotAnObject),
            "{text}"
        );
    }
}

#[test]
fn rejects_a_record_that_is_not_canonical_i_json() {
    let canonical = Members::task_create().bytes();
    let with_line_feed = [canonical.as_slice(), b"\n"].concat();
    let with_space = String::from_utf8(canonical.clone())
        .unwrap()
        .replacen(",", ", ", 1);
    let reordered = br#"{"v":1,"type":"task"}"#;
    let duplicate = br#"{"v":1,"v":1}"#;

    for bytes in [with_line_feed.as_slice(), with_space.as_bytes(), reordered] {
        assert_eq!(
            Record::parse(bytes).unwrap_err(),
            Error::Json(JsonError::NotCanonical)
        );
    }
    assert_eq!(
        Record::parse(duplicate).unwrap_err(),
        Error::Json(JsonError::DuplicateMember {
            name: "v".to_owned()
        })
    );
    assert_eq!(
        Record::parse(b"{\"v\":\xff}").unwrap_err(),
        Error::Json(JsonError::InvalidUtf8)
    );
}

#[test]
fn rejects_an_understood_operation_that_lacks_a_required_member() {
    for member in ["v", "type", "op", "nonce", "author"] {
        assert_rejects(
            Members::task_create().without(member),
            Error::MissingMember(member),
        );
    }
    for member in ["lamport", "payload", "ts", "source"] {
        assert_wire_error(
            Members::task_create().without(member),
            &format!("missing field `{member}`"),
        );
    }
}

#[test]
fn rejects_an_integer_member_outside_0_to_2_to_the_53_minus_1() {
    for (member, raw) in [
        ("v", "-1"),
        ("v", "1.5"),
        ("v", r#""1""#),
        ("lamport", "9007199254740992"),
    ] {
        assert_rejects(
            Members::task_create().set(member, raw),
            wrong_form(member, INTEGER),
        );
    }
    for (member, raw) in [
        ("lamport", "-1"),
        ("ts", "-1"),
        ("ts", "1.5"),
        ("ts", "null"),
    ] {
        assert_wire_error(Members::task_create().set(member, raw), "expected u64");
    }
}

#[test]
fn an_in_range_integer_that_exceeds_the_timestamp_limit_is_corrupt() {
    let at_limit = Members::task_create().set("ts", "253402207200999");
    let future = Members::task_create().set("ts", "253402207201000");

    assert!(Record::parse(&at_limit.bytes()).is_ok());
    assert_eq!(
        Record::parse(&future.bytes()).unwrap_err(),
        wrong_form(
            "ts",
            "milliseconds from the Unix epoch through 9999-12-30T22:00:00.999Z",
        )
    );
}

#[test]
fn rejects_a_zero_version_as_corrupt() {
    assert_rejects(
        Members::task_create().set("v", "0"),
        wrong_form("v", "a whole number from 1 to 2^53 - 1"),
    );
}

#[test]
fn rejects_a_lamport_time_of_zero() {
    assert_rejects(
        Members::task_create().set("lamport", "0"),
        wrong_form("lamport", "a whole number from 1 to 2^53 - 1"),
    );
}

#[test]
fn rejects_a_type_that_does_not_match_the_name_pattern() {
    for raw in [
        r#""Task""#,
        r#""1x""#,
        r#""""#,
        r#""a-b""#,
        &format!(r#""a{}""#, "b".repeat(32)),
    ] {
        assert_rejects(
            Members::task_create().set("type", raw),
            wrong_form("type", "a type name"),
        );
    }
}

#[test]
fn a_bad_envelope_member_names_its_position_in_the_record() {
    use std::error::Error as _;

    let bytes = Members::task_create().set("extra", "true").bytes();
    let error = Record::parse(&bytes).unwrap_err();
    let cause = error.source().unwrap().to_string();
    assert!(cause.contains("unknown field `extra`"), "{cause}");
    assert!(cause.contains("line 1 column"), "{cause}");
}

#[test]
fn rejects_an_unexpected_envelope_member_at_a_known_version() {
    for name in ["color", "meta"] {
        let bytes = Members::task_create()
            .set(name, r#"{"tool":"other"}"#)
            .bytes();
        let Err(Error::Json(JsonError::Decode(source))) = Record::parse(&bytes) else {
            panic!("expected a shape error for {name}");
        };
        assert!(
            source
                .to_string()
                .contains(&format!("unknown field `{name}`")),
            "{source}"
        );
    }
}

#[test]
fn rejects_unknown_sources_and_import() {
    for source in [r#""script""#, r#""import""#] {
        assert!(Record::parse(&Members::task_create().set("source", source).bytes()).is_err());
    }
}

#[test]
fn a_revision_one_create_cannot_have_provenance() {
    assert_rejects(
        Members::imported_task()
            .set("v", "1")
            .set("source", r#""command""#),
        Error::ForbiddenMember("provenance"),
    );
}

#[test]
fn an_import_create_requires_its_provenance_author_and_nonce() {
    for member in ["provenance", "author", "nonce"] {
        assert_rejects(
            Members::imported_task().without(member),
            Error::MissingMember(member),
        );
        assert!(matches!(
            Record::parse(&Members::imported_task().set(member, "null").bytes()),
            Err(Error::Json(_))
        ));
    }
}

#[test]
fn an_import_must_create_a_task_or_project() {
    for change in [
        set_field(Members::imported_task()),
        Members::imported_task().set("type", r#""identity""#),
    ] {
        assert_rejects(change, Error::ImportRequiresCreate);
    }
    assert_rejects(
        Members::imported_task().set("source", r#""merge""#),
        wrong_form("source", "`import`"),
    );
}

#[test]
fn import_provenance_has_exactly_the_commit_and_path() {
    for raw in [
        r#"{"path":"APP"}"#,
        r#"{"commit":"1234567890abcdef1234567890abcdef12345678"}"#,
        r#"{"commit":"1234567890abcdef1234567890abcdef12345678","path":"APP","line":1}"#,
        r#"{"commit":"1234567890abcdef1234567890abcdef12345678","path":null}"#,
        r#"{"commit":"1234567890abcdef1234567890abcdef12345678","path":42}"#,
        r#"{"commit":null,"path":"APP"}"#,
        r#"["1234567890abcdef1234567890abcdef12345678","APP"]"#,
    ] {
        let error =
            Record::parse(&Members::imported_task().set("provenance", raw).bytes()).unwrap_err();
        assert!(!matches!(error, Error::NewerOperation(_)), "{raw}: {error}");
    }
}

#[test]
fn import_provenance_requires_a_full_lowercase_git_id() {
    for commit in [
        "abc",
        "1234567890ABCDEF1234567890ABCDEF12345678",
        "x234567890abcdef1234567890abcdef12345678",
    ] {
        let raw = format!(r#"{{"commit":"{commit}","path":"APP"}}"#);
        assert_rejects(
            Members::imported_task().set("provenance", raw),
            wrong_form(
                "provenance.commit",
                "a Git commit ID of 40 lowercase hexadecimal digits",
            ),
        );
    }
}

#[test]
fn import_provenance_requires_an_exact_git_tree_path() {
    for path in [
        "",
        "/APP",
        "APP/",
        "APP//a",
        "./APP",
        "APP/../a",
        "APP/.",
        "APP/a\n.md",
        "APP/a\t.md",
        "APP/a\0.md",
    ] {
        assert_rejects(
            Members::imported_task().set("provenance", crate::support::provenance(path)),
            wrong_form(
                "provenance.path",
                "a path relative to the source commit's root, without control characters",
            ),
        );
    }
}

#[test]
fn rejects_a_payload_that_is_not_an_object() {
    for raw in ["[]", "null", r#""x""#, "1"] {
        assert_rejects(
            Members::task_create().set("payload", raw),
            wrong_form("payload", "an object"),
        );
    }
}

#[test]
fn rejects_a_type_an_op_or_a_source_that_is_not_a_string() {
    for member in ["type", "op"] {
        assert_rejects(
            Members::task_create().set(member, "1"),
            wrong_form(member, "a string"),
        );
    }
    assert_wire_error(
        Members::task_create().set("source", "1"),
        "expected a string",
    );
}

#[test]
fn rejects_an_id_valued_member_that_is_not_a_52_symbol_id() {
    for raw in [r#""k3x9""#, &format!(r#""{}""#, id(1).to_uppercase())] {
        assert_rejects(
            Members::task_create().set("author", raw),
            wrong_form("author", AN_ID),
        );
        assert_rejects(
            set_field(Members::task_create()).set("entity", raw),
            wrong_form("entity", AN_ID),
        );
    }
    for raw in ["1", "null"] {
        assert_wire_error(
            Members::task_create().set("author", raw),
            "expected a string",
        );
        assert_wire_error(
            set_field(Members::task_create()).set("entity", raw),
            "expected a string",
        );
    }
}

#[test]
fn rejects_a_nonce_that_is_not_a_26_symbol_nonce() {
    for raw in [r#""abc""#, &format!(r#""{}""#, id(1))] {
        assert_rejects(
            Members::task_create().set("nonce", raw),
            wrong_form("nonce", "a random value of 26 characters"),
        );
    }
    assert_wire_error(
        Members::task_create().set("nonce", "1"),
        "expected a string",
    );
}

#[test]
fn a_create_has_no_entity_member_and_every_other_operation_has_one() {
    assert_rejects(
        Members::task_create().set("entity", format!(r#""{}""#, id(3))),
        Error::CreateHasEntity(id(3).parse().unwrap()),
    );
    assert_rejects(
        set_field(Members::task_create()).without("entity"),
        Error::ChangeHasNoEntity(OpKind::SetField),
    );
}

#[test]
fn rejects_resolves_that_is_not_a_sorted_set_of_ids() {
    let (low, high) = {
        let mut ids = [id(10), id(11)];
        ids.sort();
        (ids[0].clone(), ids[1].clone())
    };
    for raw in [
        "[]".to_owned(),
        r#"["k3x9"]"#.to_owned(),
        format!(r#"["{high}","{low}"]"#),
        format!(r#"["{low}","{low}"]"#),
    ] {
        assert_rejects(
            Members::task_create().set("resolves", raw),
            wrong_form("resolves", IDS),
        );
    }
    assert_wire_error(
        Members::task_create().set("resolves", "1"),
        "expected a sequence",
    );
}

#[test]
fn a_merge_made_operation_has_no_nonce_and_no_author() {
    assert!(Record::parse(&merge_made(Members::task_create()).bytes()).is_ok());
    assert_rejects(
        merge_made(Members::task_create())
            .set("nonce", format!(r#""{}""#, crate::support::nonce_text())),
        Error::ForbiddenMember("nonce"),
    );
    assert_rejects(
        merge_made(Members::task_create()).set("author", format!(r#""{}""#, id(1))),
        Error::ForbiddenMember("author"),
    );
}

#[test]
fn only_the_create_of_an_identity_may_omit_the_author() {
    let identity_create = Members::task_create()
        .set("type", r#""identity""#)
        .without("author");
    assert!(Record::parse(&identity_create.bytes()).is_ok());
    assert_rejects(
        identity_create.clone().set("type", r#""project""#),
        Error::MissingMember("author"),
    );
    assert_rejects(
        set_field(identity_create.set("type", r#""identity""#)).without("author"),
        Error::MissingMember("author"),
    );
}

#[test]
fn rejects_a_record_nested_deeper_than_128_levels() {
    let record_with_payload_depth = |arrays: usize| {
        // The record is depth 1, the payload 2, and each array adds 1.
        let nested = format!(r#"{}{}"#, "[".repeat(arrays), "]".repeat(arrays));
        Members::task_create().set("payload", format!(r#"{{"x":{nested}}}"#))
    };

    assert!(Record::parse(&record_with_payload_depth(126).bytes()).is_ok());
    assert_eq!(
        Record::parse(record_with_payload_depth(127).text().as_bytes()).unwrap_err(),
        Error::Json(JsonError::TooDeep)
    );
}

#[test]
fn a_json_error_keeps_the_decoder_as_its_cause() {
    use std::error::Error as _;

    let error = Record::parse(b"[").unwrap_err();

    assert_eq!(error.to_string(), "Couldn't read the JSON");
    assert!(
        error
            .source()
            .unwrap()
            .to_string()
            .contains("line 1 column 1")
    );
}

#[test]
fn every_error_names_the_part_of_the_change_record_that_is_wrong() {
    let cases = [
        (Error::NotAnObject, "The change record isn't a JSON object"),
        (
            Error::MissingMember("type"),
            "The change record is missing key `type`",
        ),
        (
            Error::ForbiddenMember("type"),
            "The change record has key `type`, which isn't allowed",
        ),
        (
            Error::WrongForm {
                member: "type",
                expected: "a string",
            },
            "Key `type` in the change record isn't a string",
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}
