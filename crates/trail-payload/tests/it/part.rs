use trail_payload::Part;

use crate::support::id;

#[test]
fn every_part_prints_in_the_form_that_it_parses_from() {
    assert!("placement".parse::<Part>().is_err());
    for text in [
        "body",
        "field:status",
        &format!("relation:blocked_by:{}", id(4)),
    ] {
        let part: Part = text.parse().unwrap();

        assert_eq!(part.to_string(), text);
    }
}
