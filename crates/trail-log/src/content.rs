use std::collections::BTreeSet;

use trail_payload::{Payload, Relation};

use crate::Log;

impl Log {
    /// The body given by the last entry that sets it.
    pub fn body(&self) -> &str {
        self.entries()
            .iter()
            .rev()
            .find_map(|entry| entry.payload().body_value())
            .unwrap_or_default()
    }

    /// The relations left after applying the relation changes in log order.
    pub fn relations(&self) -> BTreeSet<Relation> {
        let mut present = BTreeSet::new();
        for entry in self.entries() {
            match entry.payload() {
                Payload::AddRelation(relation) => {
                    present.insert(relation.clone());
                }
                Payload::RemoveRelation(relation) => {
                    present.remove(relation);
                }
                _ => {}
            }
        }
        present
    }
}
