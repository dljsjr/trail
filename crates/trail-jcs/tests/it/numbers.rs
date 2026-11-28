use trail_jcs::Number;

const MAX_SAFE: u64 = (1 << 53) - 1;

#[test]
fn a_safe_integer_survives_the_round_trip_through_a_number() {
    for integer in [0, 1, 1_795_824_000_000, MAX_SAFE] {
        assert_eq!(
            Number::from_safe_integer(integer)
                .unwrap()
                .as_safe_integer(),
            Some(integer)
        );
    }
}

#[test]
fn an_integer_above_two_to_the_53_minus_1_is_not_a_number() {
    assert_eq!(Number::from_safe_integer(MAX_SAFE + 1), None);
}

#[test]
fn only_a_whole_number_in_the_safe_range_reads_as_an_integer() {
    for value in [-1.0, 0.5, 1e21, (MAX_SAFE + 1) as f64, f64::MAX] {
        assert_eq!(
            Number::new(value).unwrap().as_safe_integer(),
            None,
            "{value}"
        );
    }
    assert_eq!(Number::new(-0.0).unwrap().as_safe_integer(), Some(0));
}

#[test]
fn a_number_is_finite() {
    assert_eq!(Number::new(f64::NAN), None);
    assert_eq!(Number::new(f64::INFINITY), None);
    assert_eq!(Number::new(f64::NEG_INFINITY), None);
}
