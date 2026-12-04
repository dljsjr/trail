/// A positive integer every I-JSON reader represents exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SpecInt(u64);

impl SpecInt {
    pub const ONE: Self = Self(1);
    pub const MAX: u64 = (1 << 53) - 1;

    pub fn get(self) -> u64 {
        self.0
    }
}

impl TryFrom<u64> for SpecInt {
    type Error = InvalidSpecInt;

    fn try_from(value: u64) -> Result<Self, Self::Error> {
        if (1..=Self::MAX).contains(&value) {
            Ok(Self(value))
        } else {
            Err(InvalidSpecInt)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("The counter must be a whole number from 1 to 2^53 - 1")]
pub struct InvalidSpecInt;
