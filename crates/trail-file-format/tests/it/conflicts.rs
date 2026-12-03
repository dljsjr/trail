use trail_file_format::{
    BlockContent, BlockLabel, BlockPart, BlockValue, Entry, Error, FilePlacement, NoteLabel,
};
use trail_jcs::Value;

use crate::{parse, relation_types};

// The diff3 example in storage spec 13.5, followed by an ordinary field.
const DIFF3_FIELD: &str = "\
<<<<<<< conflict field priority: side 1 of 2
priority: HIGH
||||||| base
priority: MEDIUM
=======
priority: LOW
>>>>>>> conflict field priority: side 2 of 2
";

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
    let ordinary = trail_file_format::parse(&text, &relation_types(), false).unwrap();
    let conflicted = trail_file_format::parse(&text, &relation_types(), true).unwrap();

    assert_eq!(ordinary.body, DIFF3_BODY.trim_end_matches('\n'));
    assert!(ordinary.blocks.is_empty());
    assert!(conflicted.body.is_empty());
    assert_eq!(conflicted.blocks.len(), 1);
    assert_eq!(
        conflicted.blocks[0].label,
        BlockLabel::Part(BlockPart::Body)
    );
    assert_eq!(
        conflicted.blocks[0].content,
        BlockContent::Sides {
            base: BlockValue::Body(String::new()),
            sides: vec![
                BlockValue::Body("Our body\n".to_owned()),
                BlockValue::Body("Their body".to_owned())
            ],
        }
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
            trail_file_format::parse(&text, &relation_types(), true),
            Err(Error::MisplacedConflict { .. })
        ));
    }
    let text =
        "---\n---\n\nA plain replacement, even with literal markers\n<<<<<<<<< ordinary text\n";
    let plain = trail_file_format::parse(text, &relation_types(), true).unwrap();
    assert!(plain.blocks.is_empty());
    assert_eq!(
        plain.body,
        "A plain replacement, even with literal markers\n<<<<<<<<< ordinary text"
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
fn a_rule_note_is_a_block_between_fields_and_its_text_has_no_meaning() {
    let note = |message| {
        format!(
            "---\ntitle: Example\n<<<<<<< conflict rule future_rule {NOTE_ID}\n{message}\n>>>>>>> conflict rule future_rule {NOTE_ID} ends\nstatus: DONE\n---\n"
        )
    };
    let original = parse(
        &note("The first explanation.\n---\ntitle: Not another title"),
        &relation_types(),
    )
    .unwrap();
    let edited = parse(&note("A different explanation."), &relation_types()).unwrap();

    assert_eq!(original.blocks.len(), 1);
    assert_eq!(
        original.blocks[0].label,
        BlockLabel::Note(NoteLabel::Rule {
            name: "future_rule".to_owned(),
            id: NOTE_ID.parse().unwrap(),
        })
    );
    assert_eq!(original.blocks[0].content, BlockContent::Note);
    assert_eq!(original, edited);
    assert_eq!(
        original.frontmatter.get("status"),
        Some(&Entry::Value(Value::String("DONE".to_owned())))
    );
}

#[test]
fn a_rule_name_with_a_line_break_can_be_quoted_on_one_marker_line() {
    let label = format!(r#"rule "custom\ncheck" {NOTE_ID}"#);
    let text =
        format!("---\n<<<<<<< conflict {label}\nNote.\n>>>>>>> conflict {label} ends\n---\n");
    let page = parse(&text, &relation_types()).unwrap();

    assert_eq!(
        page.blocks[0].label,
        BlockLabel::Note(NoteLabel::Rule {
            name: "custom\ncheck".to_owned(),
            id: NOTE_ID.parse().unwrap()
        })
    );
}

#[test]
fn a_note_can_name_a_future_kind_or_an_unshown_concurrent_conflict() {
    for kind in ["future_kind", "concurrent"] {
        let text = format!(
            "---\n<<<<<<< conflict note {kind} {NOTE_ID}\nAnything here.\n>>>>>>> conflict note {kind} {NOTE_ID} ends\n---\n"
        );
        let page = parse(&text, &relation_types()).unwrap();
        assert_eq!(
            page.blocks[0].label,
            BlockLabel::Note(NoteLabel::Kind {
                kind: kind.parse().unwrap(),
                id: NOTE_ID.parse().unwrap()
            })
        );
        assert_eq!(page.blocks[0].content, BlockContent::Note);
    }
}

#[test]
fn a_note_needs_a_valid_label_and_matching_end() {
    for (open, close) in [
        (
            format!("note rule {NOTE_ID}"),
            format!("note rule {NOTE_ID}"),
        ),
        (
            "note upcoming short".to_owned(),
            "note upcoming short".to_owned(),
        ),
        (
            format!("rule \"invalid {NOTE_ID}"),
            format!("rule \"invalid {NOTE_ID}"),
        ),
        (
            format!("note upcoming {NOTE_ID}"),
            format!("note other {NOTE_ID}"),
        ),
    ] {
        let text =
            format!("---\n<<<<<<< conflict {open}\nNote.\n>>>>>>> conflict {close} ends\n---\n");
        assert_eq!(
            parse(&text, &relation_types()),
            Err(Error::MalformedConflict { line: 2 }),
            "{text}"
        );
    }
}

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
        assert_eq!(
            trail_file_format::parse(&text, &relation_types(), true),
            Err(Error::MalformedConflict { line: 4 }),
            "{text}"
        );
    }
}

#[test]
fn a_snapshot_block_reads_its_base_and_three_sides_in_file_order() {
    let text = format!("---\n---\n\n{SNAPSHOT_BODY}");
    let lf = trail_file_format::parse(&text, &relation_types(), true).unwrap();
    let crlf = trail_file_format::parse(
        &text.trim_end_matches('\n').replace('\n', "\r\n"),
        &relation_types(),
        true,
    )
    .unwrap();
    assert_eq!(lf, crlf);
    assert_eq!(
        lf.blocks[0].content,
        BlockContent::Sides {
            base: BlockValue::Body("---".to_owned()),
            sides: vec![
                BlockValue::Body("<<<<<<< ordinary marker text".to_owned()),
                BlockValue::Body(String::new()),
                BlockValue::Body("Third body".to_owned())
            ],
        }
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
fn a_placement_block_occupies_all_three_placement_keys() {
    let text = format!("---\n{DIFF3_PLACEMENT}---\n");
    let page = parse(&text, &relation_types()).unwrap();
    let placement = |project: &str, kind: &str, parent: Option<&str>| {
        BlockValue::Placement(FilePlacement {
            project: project.to_owned(),
            kind: kind.to_owned(),
            parent: parent.map(str::to_owned),
        })
    };
    assert_eq!(
        page.blocks[0].content,
        BlockContent::Sides {
            base: placement("WEB", "TASK", None),
            sides: vec![
                placement("APP", "TASK", None),
                placement("WEB", "SUBTASK", Some("WEB-abcd"))
            ],
        }
    );

    for key in ["project", "kind", "parent"] {
        let text = format!("---\n{DIFF3_PLACEMENT}{key}: duplicate\n---\n");
        assert_eq!(
            parse(&text, &relation_types()),
            Err(Error::DuplicateKey(key.to_owned()))
        );
    }
}

#[test]
fn an_invalid_placement_inside_a_block_is_refused() {
    for side in [
        "kind: TASK",
        "project: APP",
        "project: APP\nkind: TASK\nother: some value",
        "project: APP\nkind: true",
        "project: APP\nkind: TASK\nparent: true",
    ] {
        let block = DIFF3_PLACEMENT.replace("project: APP\nkind: TASK", side);
        assert_eq!(
            parse(&format!("---\n{block}---\n"), &relation_types()),
            Err(Error::InvalidConflictValue { line: 2 }),
            "{side}"
        );
    }
    let block = DIFF3_PLACEMENT.replace("project: APP", "project: APP\nproject: WEB");
    assert_eq!(
        parse(&format!("---\n{block}---\n"), &relation_types()),
        Err(Error::DuplicateKey("project".to_owned()))
    );
}

#[test]
fn title_is_the_label_for_a_conflict_on_the_title_field() {
    let block = DIFF3_FIELD
        .replace("field priority", "title")
        .replace("priority:", "title:");
    let page = parse(&format!("---\n{block}---\n"), &relation_types()).unwrap();

    assert_eq!(
        page.blocks[0].label,
        BlockLabel::Part(BlockPart::Field("title".parse().unwrap()))
    );
    assert_eq!(
        page.blocks[0].content,
        BlockContent::Sides {
            base: BlockValue::Field(Value::String("MEDIUM".to_owned())),
            sides: vec![
                BlockValue::Field(Value::String("HIGH".to_owned())),
                BlockValue::Field(Value::String("LOW".to_owned())),
            ],
        }
    );
}

#[test]
fn field_title_is_not_the_label_for_a_title_conflict() {
    let block = DIFF3_FIELD
        .replace("field priority", "field title")
        .replace("priority:", "title:");

    assert_eq!(
        parse(&format!("---\n{block}---\n"), &relation_types()),
        Err(Error::MalformedConflict { line: 2 })
    );
}

#[test]
fn a_diff3_field_block_reads_the_same_values_with_wider_markers_and_quoted_scalars() {
    let write = |block: &str| {
        parse(&format!("---\n{block}---\n"), &relation_types())
            .unwrap()
            .blocks
    };
    let alternate = ["<", "|", "=", ">"]
        .iter()
        .fold(DIFF3_FIELD.to_owned(), |block, marker| {
            block.replace(&marker.repeat(7), &marker.repeat(12))
        })
        .replace(
            "priority: MEDIUM",
            "\n# base comment\npriority: \"MEDIUM\" # inline comment",
        );

    assert_eq!(write(DIFF3_FIELD), write(&alternate));
}

#[test]
fn a_field_cannot_appear_beside_its_own_conflict_block() {
    for frontmatter in [
        format!("{DIFF3_FIELD}priority: NORMAL\n"),
        format!("priority: NORMAL\n{DIFF3_FIELD}"),
        format!("{DIFF3_FIELD}{DIFF3_FIELD}"),
    ] {
        let text = format!("---\n{frontmatter}---\n");

        assert_eq!(
            parse(&text, &relation_types()),
            Err(Error::DuplicateKey("priority".to_owned()))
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
        assert_eq!(
            parse(&text, &relation_types()),
            Err(Error::MalformedConflict { line: 3 }),
            "{text}"
        );
    }
}

#[test]
fn a_block_that_reaches_eof_without_an_end_marker_names_the_opening_line() {
    let (open, _) = DIFF3_FIELD.rsplit_once(">>>>>>>").unwrap();
    let text = format!("---\ntitle: Example\n{open}");

    assert_eq!(
        parse(&text, &relation_types()),
        Err(Error::MalformedConflict { line: 3 })
    );
}

#[test]
fn a_field_side_cannot_show_another_field_or_more_than_one_value() {
    for side in ["status: DONE", "priority: HIGH\npriority: LOW"] {
        let block = DIFF3_FIELD.replace("priority: HIGH", side);
        let text = format!("---\n{block}---\n");
        assert_eq!(
            parse(&text, &relation_types()),
            Err(Error::InvalidConflictValue { line: 2 })
        );
    }
}

#[test]
fn a_diff3_field_block_takes_the_place_of_the_field() {
    let text = format!("---\n{DIFF3_FIELD}title: Example\n---\n");
    let page = parse(&text, &relation_types()).unwrap();

    assert_eq!(page.frontmatter.get("priority"), None);
    assert_eq!(
        page.frontmatter.get("title"),
        Some(&Entry::Value(Value::String("Example".to_owned())))
    );
}
