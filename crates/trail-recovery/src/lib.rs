//! What gets a user past a failure, as the crate that raised it knows. The
//! command line turns it into advice (SDD 10).

use std::{convert::Infallible, error::Error, fmt};

/// A way past a failure that holds for every command. A failure with neither
/// is one the user resolves from what its message names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recovery {
    /// A newer version of Trail wrote what this one can't read.
    UpdateTrail,
    /// Only a bug in Trail causes the failure.
    Bug,
}

pub trait Recover: Error {
    fn recovery(&self) -> Option<Recovery>;
}

impl Recover for Infallible {
    fn recovery(&self) -> Option<Recovery> {
        match *self {}
    }
}

/// An error whose type its holder can't name, with its classification.
#[derive(Debug)]
pub struct Classified(Box<dyn Recover + Send + Sync>);

impl Classified {
    pub fn recovery(&self) -> Option<Recovery> {
        self.0.recovery()
    }
}

impl<E: Recover + Send + Sync + 'static> From<E> for Classified {
    fn from(error: E) -> Self {
        Self(Box::new(error))
    }
}

impl fmt::Display for Classified {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl Error for Classified {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.0.source()
    }
}
