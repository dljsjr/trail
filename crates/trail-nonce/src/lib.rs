//! Nonces: 16 random bytes that make two otherwise identical operations
//! distinct (storage spec 2.4).

use std::fmt;
use std::str::FromStr;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Nonce([u8; 16]);

impl Nonce {
    pub fn generate() -> Result<Self, RandomError> {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes)?;
        Ok(Nonce(bytes))
    }
}

#[derive(Debug, thiserror::Error)]
#[error("Couldn't get random bytes from the operating system")]
pub struct RandomError(#[from] getrandom::Error);

impl fmt::Display for Nonce {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&trail_base32::encode(&self.0))
    }
}

impl fmt::Debug for Nonce {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Nonce({self})")
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error(transparent)]
pub struct ParseNonceError(#[from] trail_base32::DecodeError);

impl FromStr for Nonce {
    type Err = ParseNonceError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Ok(Nonce(trail_base32::decode(text)?))
    }
}
