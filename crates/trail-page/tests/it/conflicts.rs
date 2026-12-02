use trail_jcs::Value;
use trail_page::{BlockContent, BlockLabel, BlockPart, BlockValue, Entry, Error, parse};

use crate::relation_types;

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

#[test]
fn a_placement_block_occupies_all_three_placement_keys() {
    let block = "\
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
    let text = format!("---\n{block}---\n");
    let page = parse(&text, &relation_types()).unwrap();
    assert_eq!(page.blocks.len(), 1);

    for key in ["project", "kind", "parent"] {
        let text = format!("---\n{block}{key}: duplicate\n---\n");
        assert_eq!(
            parse(&text, &relation_types()),
            Err(Error::DuplicateKey(key.to_owned()))
        );
    }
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
    let render = |block: &str| {
        parse(&format!("---\n{block}---\n"), &relation_types())
            .unwrap()
            .blocks
    };
    let alternate = ["<", "|", "=", ">"]
        .iter()
        .fold(DIFF3_FIELD.to_owned(), |block, marker| {
            block.replace(&marker.repeat(7), &marker.repeat(12))
        })
        .replace("priority: MEDIUM", "priority: \"MEDIUM\"");

    assert_eq!(render(DIFF3_FIELD), render(&alternate));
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
