use std::collections::BTreeMap;

use trail_id::OpId;
use trail_jcs::{Object, Value, canonicalize_object};

use crate::{Error, Operation, Record};

impl Operation {
    /// Writes the operation as a canonical record.
    pub fn encode(self) -> Result<Record, Error> {
        let source = self.origin().source();
        let mut members = BTreeMap::from([
            (
                "v".to_owned(),
                Value::Number(self.revision().number().into()),
            ),
            ("type".to_owned(), text(self.entity_type().as_str())),
            ("op".to_owned(), text(self.kind().as_str())),
            (
                "payload".to_owned(),
                Value::Object(self.payload().object().clone()),
            ),
            ("lamport".to_owned(), Value::Number(self.lamport().into())),
            ("ts".to_owned(), Value::Number(self.ts.millis().into())),
            ("source".to_owned(), text(source.as_str())),
        ]);
        if let Some(provenance) = self.origin().provenance() {
            let provenance = BTreeMap::from([
                (
                    "commit".to_owned(),
                    Value::String(provenance.commit().to_string()),
                ),
                ("path".to_owned(), text(provenance.path())),
            ]);
            members.insert("provenance".to_owned(), Value::Object(provenance.into()));
        }
        if let Some(entity) = self.subject().entity() {
            members.insert("entity".to_owned(), Value::String(entity.to_string()));
        }
        if let Some(nonce) = self.origin().nonce() {
            members.insert("nonce".to_owned(), Value::String(nonce.to_string()));
        }
        if let Some(author) = self.origin().author() {
            members.insert("author".to_owned(), Value::String(author.to_string()));
        }
        if !self.resolves().is_empty() {
            let ids = self
                .resolves()
                .iter()
                .map(|id| Value::String(id.to_string()));
            members.insert("resolves".to_owned(), Value::Array(ids.collect()));
        }
        let bytes = canonicalize_object(&Object::from(members))?;
        let id = OpId::of(&bytes);
        Ok(Record {
            operation: self,
            bytes,
            id,
        })
    }
}

fn text(text: &str) -> Value {
    Value::String(text.to_owned())
}
