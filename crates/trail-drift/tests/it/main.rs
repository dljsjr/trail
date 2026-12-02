use trail_drift::{HeldReason, compare};
use trail_jcs::Value;
use trail_page::{Page, parse};
use trail_payload::Assignment;

fn task(fields: &str, body: &str) -> Page {
    read(&task_text(fields, body))
}

fn read(text: &str) -> Page {
    parse(text, &[]).unwrap()
}

fn task_text(fields: &str, body: &str) -> String {
    format!(
        "---\n{fields}\nproject: APP\nkind: TASK\n\
         created_at: 2026-12-02T00:00:00.000Z\nupdated_at: 2026-12-02T00:00:00.000Z\n---\n\n{body}\n"
    )
}

fn page(title: &str, priority: &str) -> Page {
    task(&format!("title: {title}\npriority: {priority}"), "")
}

#[test]
fn a_field_is_an_edit_only_if_it_differs_from_both_renderings() {
    let base = page("Original title", "MEDIUM");
    let tip = page("Current title", "HIGH");
    let title = "title".parse().unwrap();

    for (file, expected) in [
        (base.clone(), vec![]),
        (tip.clone(), vec![]),
        (
            page("Edited by hand", "MEDIUM"),
            vec![Assignment::Field {
                field: title,
                value: Value::String("Edited by hand".into()),
            }],
        ),
    ] {
        assert_eq!(compare(&file, &base, &tip).unwrap(), expected);
    }
}

#[test]
fn null_unsets_a_field_but_deleting_its_line_holds_the_whole_edit() {
    let base = task("title: Original\nlegacy_key: TRAIL-12", "");
    let missing = task("title: Edited", "");
    let null = task("title: Edited\nlegacy_key: null", "");

    assert_eq!(
        compare(&missing, &base, &base).unwrap_err(),
        HeldReason::MissingField("legacy_key".into())
    );
    assert!(
        compare(&null, &base, &base)
            .unwrap()
            .contains(&Assignment::Field {
                field: "legacy_key".parse().unwrap(),
                value: Value::Null,
            })
    );
}

#[test]
fn body_lines_are_one_value_for_drift() {
    let base = task("title: Original", "First paragraph\n\nSecond paragraph");
    let tip = task(
        "title: Original",
        "First paragraph\n\nDifferent second paragraph",
    );
    let file = task("title: Original", "New first paragraph\n\nSecond paragraph");

    assert_eq!(
        compare(&file, &base, &tip).unwrap(),
        [Assignment::Body(
            "New first paragraph\n\nSecond paragraph".into()
        )]
    );
}

#[test]
fn a_timestamp_is_derived_and_cannot_be_edited_or_removed() {
    let base_text = task_text("title: First", "");
    let base = read(&base_text);
    for key in ["created_at", "updated_at"] {
        let before = format!("{key}: 2026-12-02T00:00:00.000Z\n");
        for line in [format!("{key}: 2026-12-02T12:00:00.000Z\n"), String::new()] {
            let edited = read(&base_text.replace(&before, &line));
            assert_eq!(
                compare(&edited, &base, &base).unwrap_err(),
                HeldReason::Timestamp(key)
            );
        }
    }
}
