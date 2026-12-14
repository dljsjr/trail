use std::convert::Infallible;

use hegel::{TestCase, generators as gs};

use trail_citation::{show, store};
use trail_id::EntityId;
use trail_payload::Part;
use trail_schema::fields;

#[test]
fn a_mention_takes_up_the_whole_ascii_word() {
    let id = EntityId::from_bytes([0; 32]);
    let token = format!("<trail:task:{id}>");
    let literal =
        "APP-K3X9 APP-k3x9i APP-k3x9- _APP-k3x9 APP-k3x9_ xAPP-k3x9 ABCDEFGHIJKLMNOPQ-k3x9";
    let text = format!("(APP-k3x9), éAPP-k3x9漢 {literal} ZZ-0000 {token}");
    let mut looked_up = Vec::new();

    let stored = store(&Part::Body, &text, |reference| {
        looked_up.push(reference.as_str().to_owned());
        Ok::<_, Infallible>((reference.as_str() == "APP-k3x9").then_some(id))
    })
    .unwrap();

    assert_eq!(
        stored,
        format!("({token}), é{token}漢 {literal} ZZ-0000 {token}")
    );
    assert_eq!(looked_up, ["APP-k3x9", "APP-k3x9", "ZZ-0000"]);
}

#[test]
fn mentions_inside_commonmark_code_are_not_looked_up() {
    let id = EntityId::from_bytes([0; 32]);
    let token = format!("<trail:task:{id}>");
    let code = "`` `APP-k3x9` ``\n\n    APP-k3x9\n\n> ~~~APP-k3x9\n> APP-k3x9\n> ~~~";
    let input = format!("APP-k3x9 {code}\n\n\\`APP-k3x9\\`");
    let mut looked_up = 0;

    let stored = store(&Part::Body, &input, |_| {
        looked_up += 1;
        Ok::<_, Infallible>(Some(id))
    })
    .unwrap();

    assert_eq!(stored, format!("{token} {code}\n\n\\`{token}\\`"));
    assert_eq!(looked_up, 2);
}

#[test]
fn a_title_has_code_spans_but_never_code_blocks() {
    let id = EntityId::from_bytes([0; 32]);
    let token = format!("<trail:task:{id}>");

    for (title, expected) in [
        ("    `APP-k3x9` APP-k3x9", format!("    `APP-k3x9` {token}")),
        ("```APP-k3x9", format!("```{token}")),
    ] {
        let stored = store(&Part::Field(fields::TITLE), title, |_| {
            Ok::<_, Infallible>(Some(id))
        })
        .unwrap();
        assert_eq!(stored, expected);
    }
}

#[test]
fn showing_a_citation_keeps_code_and_unavailable_targets_as_written() {
    let id = EntityId::from_bytes([0; 32]);
    let unavailable = EntityId::from_bytes([1; 32]);
    let token = format!("<trail:task:{id}>");
    let other = format!("<trail:task:{unavailable}>");
    let literal = format!("`{token}`\n\n    {token}\n\n```\n{token}\n```");
    let stored = format!("See{token}, {other}, {literal}");
    let mut looked_up = Vec::new();

    let shown = show(&Part::Body, &stored, |target| {
        looked_up.push(target);
        Ok::<_, Infallible>((target == id).then(|| "APP-k3x9".to_owned()))
    })
    .unwrap();

    assert_eq!(shown, format!("SeeAPP-k3x9, {other}, {literal}"));
    assert_eq!(looked_up, [id, unavailable]);
}

#[hegel::test]
fn stored_text_round_trips_through_display_when_the_key_stays_the_same(tc: TestCase) {
    let id = EntityId::from_bytes([0; 32]);
    let key = "APP-k3x9";
    let blocks = tc.draw(
        gs::vecs(gs::sampled_from(vec![
            "See (APP-k3x9).",
            "`APP-k3x9`",
            "    APP-k3x9",
            "~~~\nAPP-k3x9\n~~~",
            "éAPP-k3x9漢 and UNKNOWN-1234",
            "APP-k3x9_",
        ]))
        .max_size(8),
    );
    let source = format!("{key}\n\n{}", blocks.join("\n\n"));
    let lookup = |reference: &trail_keys::TaskRef| {
        Ok::<_, Infallible>((reference.as_str() == key).then_some(id))
    };
    let stored = store(&Part::Body, &source, lookup).unwrap();
    let shown = show(&Part::Body, &stored, |target| {
        Ok::<_, Infallible>((id == target).then(|| key.to_owned()))
    })
    .unwrap();
    let written_back = store(&Part::Body, &shown, lookup).unwrap();

    assert_eq!(written_back, stored);
}
