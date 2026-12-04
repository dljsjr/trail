use trail_op::Timestamp;

#[test]
fn formats_the_epoch_leap_days_and_milliseconds() {
    for (millis, expected) in [
        (0, "1970-01-01T00:00:00.000Z"),
        (951_782_399_999, "2000-02-28T23:59:59.999Z"),
        (951_868_800_000, "2000-03-01T00:00:00.000Z"),
        (1_709_164_800_000, "2024-02-29T00:00:00.000Z"),
        (1_796_000_000_123, "2026-11-30T00:53:20.123Z"),
        (4_102_444_799_000, "2099-12-31T23:59:59.000Z"),
        (253_402_207_200_999, "9999-12-30T22:00:00.999Z"),
    ] {
        let instant = Timestamp::try_from(millis).unwrap();
        assert_eq!(instant.to_string(), expected);
        assert_eq!(instant.millis(), millis);
        assert_eq!(instant.seconds(), (millis / 1000) as i64);
    }
}

#[test]
fn refuses_values_beyond_the_maximum_timestamp() {
    assert!(Timestamp::try_from(Timestamp::MAX_MILLIS + 1).is_err());
    assert!(Timestamp::try_from(u64::MAX).is_err());
}
