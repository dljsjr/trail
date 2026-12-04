use std::collections::BTreeMap;

use trail_jcs::{Error, Object, Value};

fn members(names: &[&str]) -> Vec<(String, Value)> {
    names
        .iter()
        .map(|n| ((*n).to_owned(), Value::Null))
        .collect()
}

#[test]
fn members_are_kept_in_utf16_order_whatever_the_order_given() {
    let object = Object::new(members(&["\u{fb33}", "b", "😂", "a"])).unwrap();

    let names: Vec<_> = object.iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["a", "b", "😂", "\u{fb33}"]);
}

#[test]
fn a_repeated_member_name_is_an_error() {
    assert_eq!(
        Object::new(members(&["a", "b", "a"])).unwrap_err(),
        Error::DuplicateMember {
            name: "a".to_owned()
        }
    );
}

#[test]
fn a_member_is_found_by_its_name() {
    let object = Object::new([("a".to_owned(), Value::Bool(true))]).unwrap();

    assert_eq!(object.get("a"), Some(&Value::Bool(true)));
    assert_eq!(object.get("b"), None);
}

#[test]
fn an_object_made_from_a_map_holds_its_members_in_utf16_order() {
    let map: BTreeMap<_, _> = members(&["\u{fb33}", "b", "😂", "a"]).into_iter().collect();

    let object = Object::from(map);

    let names: Vec<_> = object.iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["a", "b", "😂", "\u{fb33}"]);
}
