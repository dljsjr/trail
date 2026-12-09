use std::fmt;

/// A UTC millisecond timestamp from the Unix epoch to [`Self::MAX_MILLIS`], a
/// bound that keeps every stored time a date that can be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Timestamp(jiff::Timestamp);

impl Timestamp {
    pub const EPOCH: Self = Self(jiff::Timestamp::UNIX_EPOCH);
    pub const MAX_MILLIS: u64 = 253_402_207_200_999;

    pub fn millis(self) -> u64 {
        self.0.as_millisecond().cast_unsigned()
    }

    pub fn seconds(self) -> i64 {
        self.0.as_second()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("The timestamp must be from the Unix epoch through 9999-12-30T22:00:00.999Z")]
pub struct InvalidTimestamp;

impl TryFrom<u64> for Timestamp {
    type Error = InvalidTimestamp;

    fn try_from(millis: u64) -> Result<Self, Self::Error> {
        // The time library enforces the upper bound. Convert without wrapping
        // first, because the library also accepts dates before the epoch.
        let millis = i64::try_from(millis).map_err(|_| InvalidTimestamp)?;
        jiff::Timestamp::from_millisecond(millis)
            .map(Self)
            .map_err(|_| InvalidTimestamp)
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:.3}", self.0)
    }
}
