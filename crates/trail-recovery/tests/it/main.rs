use std::{error::Error, fmt};

use trail_recovery::{Classified, Recover, Recovery};

#[derive(Debug)]
struct Outer(Inner);

#[derive(Debug)]
struct Inner;

impl fmt::Display for Outer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("outer")
    }
}

impl fmt::Display for Inner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("inner")
    }
}

impl Error for Outer {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.0)
    }
}

impl Error for Inner {}

impl Recover for Outer {
    fn recovery(&self) -> Option<Recovery> {
        Some(Recovery::UpdateTrail)
    }
}

#[test]
fn a_classified_error_reads_as_its_error_and_keeps_the_classification() {
    let error = Classified::from(Outer(Inner));

    assert_eq!(error.to_string(), "outer");
    assert_eq!(error.source().unwrap().to_string(), "inner");
    assert_eq!(error.recovery(), Some(Recovery::UpdateTrail));
}
