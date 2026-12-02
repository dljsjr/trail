use trail_jcs::Value;
use trail_page::{BlockContent, BlockLabel, BlockPart, Entry, Error, parse};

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
            base: vec!["title: MEDIUM".to_owned()],
            sides: vec![
                vec!["title: HIGH".to_owned()],
                vec!["title: LOW".to_owned()]
            ],
        }
    );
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
fn a_diff3_field_block_takes_the_place_of_the_field() {
    let text = format!("---\n{DIFF3_FIELD}title: Example\n---\n");
    let page = parse(&text, &relation_types()).unwrap();

    assert_eq!(page.frontmatter.get("priority"), None);
    assert_eq!(
        page.frontmatter.get("title"),
        Some(&Entry::Value(Value::String("Example".to_owned())))
    );
}
