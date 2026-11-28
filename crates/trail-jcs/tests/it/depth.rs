//! Nesting depth (storage spec 3.2): the top-level value is depth 1 and each
//! nested object or array adds 1; no more than `MAX_DEPTH`.

use trail_jcs::{
    Error, MAX_DEPTH, Object, Value, canonicalize, canonicalize_object, parse, parse_canonical,
};

fn nested_arrays(levels: usize) -> Value {
    (1..levels).fold(Value::Array(vec![]), |inner, _| Value::Array(vec![inner]))
}

fn nested_objects(levels: usize) -> Object {
    let innermost = Object::new([]).unwrap();
    (1..levels).fold(innermost, |inner, _| {
        Object::new([("a".to_owned(), Value::Object(inner))]).unwrap()
    })
}

#[test]
fn the_limit_is_128() {
    assert_eq!(MAX_DEPTH, 128);
}

#[test]
fn canonicalize_writes_a_value_at_the_limit_and_refuses_a_deeper_one() {
    assert_eq!(
        canonicalize(&nested_arrays(MAX_DEPTH)).unwrap().len(),
        2 * MAX_DEPTH
    );
    assert_eq!(
        canonicalize(&nested_arrays(MAX_DEPTH + 1)),
        Err(Error::TooDeep)
    );
}

#[test]
fn canonicalize_object_counts_the_object_as_depth_1() {
    assert!(canonicalize_object(&nested_objects(MAX_DEPTH)).is_ok());
    assert_eq!(
        canonicalize_object(&nested_objects(MAX_DEPTH + 1)),
        Err(Error::TooDeep)
    );
}

#[test]
fn parse_reads_a_text_at_the_limit_and_refuses_a_deeper_one() {
    let text = |levels: usize| format!("{}{}", "[".repeat(levels), "]".repeat(levels));

    assert!(parse_canonical(text(MAX_DEPTH).as_bytes()).is_ok());
    assert_eq!(parse(text(MAX_DEPTH + 1).as_bytes()), Err(Error::TooDeep));
    assert_eq!(
        parse_canonical(text(MAX_DEPTH + 1).as_bytes()),
        Err(Error::TooDeep)
    );
}

#[test]
fn a_depth_in_objects_and_arrays_counts_both() {
    let alternating = |levels: usize| {
        (1..levels).fold(Value::Array(vec![]), |inner, level| {
            if level % 2 == 0 {
                Value::Array(vec![inner])
            } else {
                Value::Object(Object::new([("a".to_owned(), inner)]).unwrap())
            }
        })
    };

    assert!(canonicalize(&alternating(MAX_DEPTH)).is_ok());
    assert_eq!(
        canonicalize(&alternating(MAX_DEPTH + 1)),
        Err(Error::TooDeep)
    );
}
