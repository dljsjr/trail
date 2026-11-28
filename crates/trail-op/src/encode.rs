use trail_jcs::{Number, Object, Value, canonicalize, parse_canonical};

use crate::parse::SAFE_INTEGER;
use crate::{CanonicalObject, Error, Operation, Record};

impl Operation {
    /// Writes the operation as a record with `v` 1. The bytes are parsed
    /// again, so a writer cannot produce what a reader rejects.
    pub fn encode(&self) -> Result<Record, Error> {
        let mut members = vec![
            ("v", integer("v", 1)?),
            ("type", text(self.entity_type.as_str())),
            ("op", text(self.kind.as_str())),
            ("payload", object(&self.payload)?),
            ("lamport", integer("lamport", self.lamport)?),
            ("ts", integer("ts", self.ts)?),
            ("source", text(self.source.as_str())),
        ];
        if let Some(entity) = self.entity {
            members.push(("entity", text(&entity.to_string())));
        }
        if let Some(nonce) = self.nonce {
            members.push(("nonce", text(&nonce.to_string())));
        }
        if let Some(author) = self.author {
            members.push(("author", text(&author.to_string())));
        }
        if !self.resolves.is_empty() {
            let ids = self.resolves.iter().map(|id| text(&id.to_string()));
            members.push(("resolves", Value::Array(ids.collect())));
        }
        if let Some(meta) = &self.meta {
            members.push(("meta", object(meta)?));
        }
        let object = Object::new(
            members
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value)),
        )?;
        Record::parse(&canonicalize(&Value::Object(object))?)
    }
}

fn text(text: &str) -> Value {
    Value::String(text.to_owned())
}

fn integer(member: &'static str, integer: u64) -> Result<Value, Error> {
    Number::from_safe_integer(integer)
        .map(Value::Number)
        .ok_or(Error::WrongForm {
            member,
            expected: SAFE_INTEGER,
        })
}

fn object(object: &CanonicalObject) -> Result<Value, Error> {
    Ok(parse_canonical(object.as_bytes())?)
}
