use trail_log::Sides;
use trail_schema::Schema;
use trail_task_md::{BlockValues, Body, Error, FieldLine, ParentReference, parse_task};

use crate::{field, parse, string};

// A field in a conflict with two sides, followed by an ordinary field.
const DIFF3_FIELD: &str = "\
<<<<<<< conflict field priority: side 1 of 2
priority: HIGH
||||||| base
priority: MEDIUM
=======
priority: LOW
>>>>>>> conflict field priority: side 2 of 2
";

const DIFF3_PARENT: &str = "\
<<<<<<< conflict parent: side 1 of 2
project: APP
||||||| base
project: WEB
=======
parent: WEB-abcd
>>>>>>> conflict parent: side 2 of 2
";

#[test]
fn a_parent_block_can_show_a_project_and_a_task_as_sides() {
    let file = parse(&format!("---\n{DIFF3_PARENT}kind: TASK\n---\n")).unwrap();

    assert_eq!(file.placement.project, None);
    assert_eq!(file.placement.parent, None);
    let block = file.parent_block.unwrap();
    let ParentReference::Project(base) = block.base else {
        panic!("expected a project base")
    };
    let ParentReference::Project(first) = block.sides.first else {
        panic!("expected a project side")
    };
    let ParentReference::Task(second) = block.sides.second else {
        panic!("expected a task side")
    };
    assert_eq!(
        (base.as_str(), first.as_str(), second.as_str()),
        ("WEB", "APP", "WEB-abcd")
    );
}

#[test]
fn a_parent_block_replaces_both_location_lines() {
    for duplicate in ["project: APP\n", "parent: WEB-abcd\n", DIFF3_PARENT] {
        let text = format!("---\n{DIFF3_PARENT}{duplicate}---\n");
        let result = parse(&text);
        assert!(
            matches!(&result, Err(Error::DuplicateKey(key)) if key == "project" || key == "parent"),
            "{result:?}"
        );
    }
}

const DIFF3_BODY: &str = "\
<<<<<<< conflict body: side 1 of 2
Our body

||||||| base
=======
Their body
>>>>>>> conflict body: side 2 of 2
";

#[test]
fn only_a_body_that_was_in_conflict_is_read_as_a_body_block() {
    let text = format!("---\n---\n\n{DIFF3_BODY}");
    let ordinary = parse_task(&text, &Schema::format_1(), None).unwrap();
    let conflicted = parse_task(&text, &Schema::format_1(), Some(7)).unwrap();

    assert_eq!(
        ordinary.body,
        Body::Plain(DIFF3_BODY.trim_end_matches('\n').into())
    );
    assert_eq!(
        conflicted.body,
        Body::Block(BlockValues {
            base: String::new(),
            sides: Sides {
                first: "Our body\n".into(),
                second: "Their body".into(),
                rest: vec![]
            },
        })
    );
}

#[test]
fn plain_text_beside_a_body_block_does_not_replace_the_block() {
    for body in [
        format!("intro\n{DIFF3_BODY}"),
        format!("{DIFF3_BODY}outro\n"),
    ] {
        let text = format!("---\n---\n\n{body}");
        assert!(matches!(
            parse_task(&text, &Schema::format_1(), Some(7)),
            Err(Error::MisplacedConflict { .. })
        ));
    }
    let text =
        "---\n---\n\nA plain replacement, even with literal markers\n<<<<<<<<< ordinary text\n";
    let plain = parse_task(text, &Schema::format_1(), Some(7)).unwrap();
    assert_eq!(
        plain.body,
        Body::Plain(
            "A plain replacement, even with literal markers\n<<<<<<<<< ordinary text".into()
        )
    );
}

const SNAPSHOT_BODY: &str = "\
<<<<<<<< conflict body
++++++++ side 1 of 3
<<<<<<< ordinary marker text
-------- base
---
++++++++ side 2 of 3
++++++++ side 3 of 3
Third body
>>>>>>>> conflict body ends
";

const NOTE_ID: &str = "0123456789abcdefghjkmnpqrstvwxyz0123456789abcdefghjg";

#[test]
fn a_snapshot_block_requires_one_base_and_the_declared_sides_in_order() {
    for body in [
        SNAPSHOT_BODY.replace("side 1 of 3", "side 1 of 2"),
        SNAPSHOT_BODY.replace("side 2 of 3", "side 2 of 4"),
        SNAPSHOT_BODY.replace("side 2 of 3", "side 3 of 3"),
        SNAPSHOT_BODY.replace("-------- base\n", ""),
        SNAPSHOT_BODY.replace("++++++++ side 3 of 3\n", ""),
    ] {
        let text = format!("---\n---\n\n{body}");
        assert!(
            matches!(
                parse_task(&text, &Schema::format_1(), Some(8)),
                Err(Error::MalformedConflict { line: 4 })
            ),
            "{text}"
        );
    }
}

#[test]
fn a_snapshot_block_reads_its_base_and_three_sides_in_file_order() {
    let text = format!("---\n---\n\n{SNAPSHOT_BODY}");
    let lf = parse_task(&text, &Schema::format_1(), Some(8)).unwrap();
    let crlf = parse_task(
        &text.trim_end_matches('\n').replace('\n', "\r\n"),
        &Schema::format_1(),
        Some(7),
    )
    .unwrap();
    assert_eq!(lf, crlf);
    assert_eq!(
        lf.body,
        Body::Block(BlockValues {
            base: "---".into(),
            sides: Sides {
                first: "<<<<<<< ordinary marker text".into(),
                second: String::new(),
                rest: vec!["Third body".into()]
            },
        })
    );
}

const DIFF3_PLACEMENT: &str = "\
<<<<<<< conflict placement: side 1 of 2
project: APP
kind: TASK
||||||| base
project: WEB
kind: TASK
=======
project: WEB
kind: SUBTASK
parent: WEB-abcd
>>>>>>> conflict placement: side 2 of 2
";

#[test]
fn placement_and_note_blocks_are_not_supported() {
    let rule = format!(
        "<<<<<<< conflict rule future_rule {NOTE_ID}\nRule\n>>>>>>> conflict rule future_rule {NOTE_ID} ends\n"
    );
    let note = format!(
        "<<<<<<< conflict note future {NOTE_ID}\nNote\n>>>>>>> conflict note future {NOTE_ID} ends\n"
    );
    for block in [DIFF3_PLACEMENT, &rule, &note] {
        assert!(
            matches!(
                parse(&format!("---\n{block}---\n")),
                Err(Error::MalformedConflict { line: 2 })
            ),
            "{block}"
        );
    }
}

#[test]
fn title_is_the_label_for_a_conflict_on_the_title_field() {
    let block = DIFF3_FIELD
        .replace("field priority", "title")
        .replace("priority:", "title:");
    let file = parse(&format!("---\n{block}---\n")).unwrap();

    assert_eq!(
        file.fields.get(&"title".parse().unwrap()),
        Some(&FieldLine::Block(BlockValues {
            base: Some(string("MEDIUM")),
            sides: Sides {
                first: Some(string("HIGH")),
                second: Some(string("LOW")),
                rest: vec![]
            },
        }))
    );
}

#[test]
fn field_title_is_not_the_label_for_a_title_conflict() {
    let block = DIFF3_FIELD
        .replace("field priority", "field title")
        .replace("priority:", "title:");

    assert!(matches!(
        parse(&format!("---\n{block}---\n")),
        Err(Error::MalformedConflict { line: 2 })
    ));
}

#[test]
fn a_diff3_field_block_reads_the_same_values_with_wider_markers_and_quoted_scalars() {
    let read = |block: &str| parse(&format!("---\n{block}---\n")).unwrap().fields;
    let alternate = ["<", "|", "=", ">"]
        .iter()
        .fold(DIFF3_FIELD.to_owned(), |block, marker| {
            block.replace(&marker.repeat(7), &marker.repeat(12))
        })
        .replace(
            "priority: MEDIUM",
            "\n# base comment\npriority: \"MEDIUM\" # inline comment",
        );

    assert_eq!(read(DIFF3_FIELD), read(&alternate));
}

#[test]
fn a_field_cannot_appear_beside_its_own_conflict_block() {
    for frontmatter in [
        format!("{DIFF3_FIELD}priority: NORMAL\n"),
        format!("priority: NORMAL\n{DIFF3_FIELD}"),
        format!("{DIFF3_FIELD}{DIFF3_FIELD}"),
    ] {
        let text = format!("---\n{frontmatter}---\n");

        let result = parse(&text);
        assert!(
            matches!(&result, Err(Error::DuplicateKey(key)) if key == "priority"),
            "{result:?}"
        );
    }
}

#[test]
fn a_diff3_field_block_requires_matching_markers() {
    for block in [
        DIFF3_FIELD.replace(">>>>>>> conflict field priority", ">>>>>>> conflict title"),
        DIFF3_FIELD.replace("||||||| base", "|||||| base"),
        DIFF3_FIELD.replace("side 1 of 2", "side 1 of 3"),
        DIFF3_FIELD.replace("priority: HIGH", "++++++++ a stray marker\npriority: HIGH"),
        "<<<<<<< conflict title\n".to_owned(),
    ] {
        let text = format!("---\ntitle: Example\n{block}---\n");
        assert!(
            matches!(parse(&text), Err(Error::MalformedConflict { line: 3 })),
            "{text}"
        );
    }
}

#[test]
fn a_block_that_reaches_eof_without_an_end_marker_names_the_opening_line() {
    let (open, _) = DIFF3_FIELD.rsplit_once(">>>>>>>").unwrap();
    let text = format!("---\ntitle: Example\n{open}");

    assert!(matches!(
        parse(&text),
        Err(Error::MalformedConflict { line: 3 })
    ));
}

#[test]
fn a_field_side_cannot_show_another_field_or_more_than_one_value() {
    for side in ["status: DONE", "priority: HIGH\nstatus: DONE"] {
        let block = DIFF3_FIELD.replace("priority: HIGH", side);
        let text = format!("---\n{block}---\n");
        assert!(matches!(
            parse(&text),
            Err(Error::InvalidConflictValue { line: 2 })
        ));
    }
}

#[test]
fn a_conflict_block_cannot_name_a_field_outside_the_task_schema() {
    let text = format!("---\n{}---\n", DIFF3_FIELD.replace("priority", "email"));
    assert!(matches!(
        parse(&text),
        Err(Error::UnknownKey(key)) if key == "email"
    ));
}

#[test]
fn a_diff3_field_block_takes_the_place_of_the_field() {
    let text = format!("---\n{DIFF3_FIELD}title: Example\n---\n");
    let file = parse(&text).unwrap();

    assert_eq!(field(&file, "priority"), None);
    assert_eq!(field(&file, "title"), Some(&string("Example")));
}
