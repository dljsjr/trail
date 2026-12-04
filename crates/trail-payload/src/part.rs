use std::{fmt, str::FromStr};

use crate::{Part, Relation};

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("Not a valid part: expected body, field:<name>, or relation:<type>:<peer>")]
pub struct InvalidPart;

impl FromStr for Part {
    type Err = InvalidPart;

    fn from_str(text: &str) -> Result<Self, InvalidPart> {
        if text == "body" {
            return Ok(Part::Body);
        }
        if let Some(field) = text.strip_prefix("field:") {
            return field.parse().map(Part::Field).map_err(|_| InvalidPart);
        }
        let (relation, peer) = text
            .strip_prefix("relation:")
            .and_then(|rest| rest.split_once(':'))
            .ok_or(InvalidPart)?;
        Ok(Part::Relation(Relation {
            relation: relation.parse().map_err(|_| InvalidPart)?,
            peer: peer.parse().map_err(|_| InvalidPart)?,
        }))
    }
}

/// The text form that `from_str` reads: `body`, `field:<name>`, or
/// `relation:<type>:<peer id>`.
impl fmt::Display for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Part::Body => f.write_str("body"),
            Part::Field(field) => write!(f, "field:{field}"),
            Part::Relation(Relation { relation, peer }) => {
                write!(f, "relation:{relation}:{peer}")
            }
        }
    }
}
