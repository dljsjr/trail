use trail_id::OpId;
use trail_jcs::{Object, Value, canonicalize, parse_canonical};

use crate::{CanonicalObject, Error, Operation, Record};

impl Operation {
    /// Writes the operation as a canonical record.
    pub fn encode(&self) -> Result<Record, Error> {
        let mut members = vec![
            ("type", text(self.entity_type().as_str())),
            ("op", text(self.kind().as_str())),
            ("payload", object(&self.payload)?),
            ("lamport", Value::Number(self.lamport().into())),
            ("ts", Value::Number(self.ts.millis().into())),
            ("source", text(self.origin().source().as_str())),
        ];
        let version: u64 = if let Some(provenance) = self.origin().provenance() {
            let provenance = Object::new([
                ("commit".to_owned(), text(&provenance.commit().to_string())),
                ("path".to_owned(), text(provenance.path())),
            ])?;
            members.push(("provenance", Value::Object(provenance)));
            2
        } else {
            1
        };
        members.push(("v", Value::Number(version.into())));
        if let Some(entity) = self.subject().entity() {
            members.push(("entity", text(&entity.to_string())));
        }
        if let Some(nonce) = self.origin().nonce() {
            members.push(("nonce", text(&nonce.to_string())));
        }
        if let Some(author) = self.origin().author() {
            members.push(("author", text(&author.to_string())));
        }
        if !self.resolves().is_empty() {
            let ids = self.resolves().iter().map(|id| text(&id.to_string()));
            members.push(("resolves", Value::Array(ids.collect())));
        }
        let object = Object::new(
            members
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value)),
        )?;
        let bytes = canonicalize(&Value::Object(object))?;
        let id = OpId::of(&bytes);
        Ok(Record {
            operation: self.clone(),
            bytes,
            id,
        })
    }
}

fn text(text: &str) -> Value {
    Value::String(text.to_owned())
}

fn object(object: &CanonicalObject) -> Result<Value, Error> {
    Ok(parse_canonical(object.as_bytes())?)
}
