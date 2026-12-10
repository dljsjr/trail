use trail_id::OpId;
use trail_op::Record;
use trail_recovery::{Classified, Recover, Recovery};

/// The causal order between the operations of one entity's log, within the
/// histories that a merge brings together.
pub trait Causality {
    type Error: Into<Classified>;

    /// Whether `a` causally precedes `b`. Two operations are concurrent when
    /// neither precedes the other.
    fn precedes(&self, a: &Record, b: &Record) -> Result<bool, Self::Error>;
}

/// An operation that neither history introduced, which only a bug in Trail
/// can ask about.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("Change {0} is in neither of the histories being merged")]
pub struct NotIntroduced(pub OpId);

impl Recover for NotIntroduced {
    fn recovery(&self) -> Option<Recovery> {
        Some(Recovery::Bug)
    }
}
