use std::str::FromStr;

use trail_id::OpId;
use trail_jcs::{Object, Value, parse_canonical};

use crate::{CanonicalObject, EntityType, Error, Foreign, Form, OpKind, Operation, Record, Source};

const KNOWN_MEMBERS: [&str; 12] = [
    "v", "type", "entity", "op", "payload", "lamport", "nonce", "ts", "author", "source",
    "resolves", "meta",
];

pub(crate) fn record(bytes: &[u8]) -> Result<Record, Error> {
    let Value::Object(object) = parse_canonical(bytes)? else {
        return Err(Error::NotAnObject);
    };
    let foreign = foreign(&object)?;
    let form = match understood(&object, &foreign)? {
        Some(operation) => Form::Understood(operation),
        None => Form::NotUnderstood(foreign),
    };
    Ok(Record {
        bytes: bytes.to_vec(),
        id: OpId::of(bytes),
        form,
    })
}

/// The members whose form every revision keeps (storage spec 15.2).
fn foreign(object: &Object) -> Result<Foreign, Error> {
    let op = string(object, "op")?.to_owned();
    let entity = optional(object, "entity", AN_ID)?;
    match (op == "create", &entity) {
        (true, Some(_)) => return Err(Error::ForbiddenMember("entity")),
        (false, None) => return Err(Error::MissingMember("entity")),
        _ => {}
    }
    let entity_type = string(object, "type")?.to_owned();
    if !is_type_name(&entity_type) {
        return Err(Error::WrongForm {
            member: "type",
            expected: "a type name",
        });
    }
    let lamport = integer(object, "lamport")?;
    if lamport == 0 {
        return Err(Error::WrongForm {
            member: "lamport",
            expected: "an integer from 1 to 2^53 - 1",
        });
    }
    Ok(Foreign {
        v: integer(object, "v")?,
        entity_type,
        op,
        entity,
        lamport,
        resolves: resolves(object)?,
    })
}

fn understood(object: &Object, foreign: &Foreign) -> Result<Option<Operation>, Error> {
    let has_unknown_member = object
        .iter()
        .any(|(name, _)| !KNOWN_MEMBERS.contains(&name));
    let (Some(entity_type), Some(kind)) = (
        EntityType::from_name(&foreign.entity_type),
        OpKind::from_name(&foreign.op),
    ) else {
        return Ok(None);
    };
    if foreign.v != 1 || has_unknown_member {
        return Ok(None);
    }
    let source = Source::from_name(string(object, "source")?);
    let merged = source == Source::Merge;
    let nonce = optional(object, "nonce", "a nonce")?;
    let author = optional(object, "author", AN_ID)?;
    match (merged, nonce.is_some()) {
        (true, true) => return Err(Error::ForbiddenMember("nonce")),
        (false, false) => return Err(Error::MissingMember("nonce")),
        _ => {}
    }
    let may_omit_author = merged || (entity_type == EntityType::Identity && kind == OpKind::Create);
    match (merged, author.is_some()) {
        (true, true) => return Err(Error::ForbiddenMember("author")),
        (false, false) if !may_omit_author => return Err(Error::MissingMember("author")),
        _ => {}
    }
    Ok(Some(Operation {
        entity_type,
        kind,
        entity: foreign.entity,
        lamport: foreign.lamport,
        resolves: foreign.resolves.clone(),
        nonce,
        ts: integer(object, "ts")?,
        author,
        source,
        meta: meta(object)?,
        payload: match required(object, "payload")? {
            Value::Object(payload) => CanonicalObject::of(payload),
            _ => {
                return Err(Error::WrongForm {
                    member: "payload",
                    expected: "an object",
                });
            }
        },
    }))
}

const AN_ID: &str = "an id";
pub(crate) const SAFE_INTEGER: &str = "an integer from 0 to 2^53 - 1";

fn is_type_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && name.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn required<'a>(object: &'a Object, member: &'static str) -> Result<&'a Value, Error> {
    object.get(member).ok_or(Error::MissingMember(member))
}

fn string<'a>(object: &'a Object, member: &'static str) -> Result<&'a str, Error> {
    match required(object, member)? {
        Value::String(text) => Ok(text),
        _ => Err(Error::WrongForm {
            member,
            expected: "a string",
        }),
    }
}

fn integer(object: &Object, member: &'static str) -> Result<u64, Error> {
    match required(object, member)? {
        Value::Number(number) => number.as_safe_integer(),
        _ => None,
    }
    .ok_or(Error::WrongForm {
        member,
        expected: SAFE_INTEGER,
    })
}

fn text_as<T: FromStr>(
    value: &Value,
    member: &'static str,
    expected: &'static str,
) -> Result<T, Error> {
    match value {
        Value::String(text) => text.parse().ok(),
        _ => None,
    }
    .ok_or(Error::WrongForm { member, expected })
}

fn optional<T: FromStr>(
    object: &Object,
    member: &'static str,
    expected: &'static str,
) -> Result<Option<T>, Error> {
    object
        .get(member)
        .map(|value| text_as(value, member, expected))
        .transpose()
}

/// A set (storage spec 3.1, rule 3), absent when empty.
fn resolves(object: &Object) -> Result<Vec<OpId>, Error> {
    let Some(value) = object.get("resolves") else {
        return Ok(Vec::new());
    };
    let wrong_form = Error::WrongForm {
        member: "resolves",
        expected: "an array of ids",
    };
    let Value::Array(items) = value else {
        return Err(wrong_form);
    };
    let ids: Vec<OpId> = items
        .iter()
        .map(|item| text_as(item, "resolves", "an array of ids"))
        .collect::<Result<_, _>>()?;
    let ascending = ids.windows(2).all(|pair| pair[0] < pair[1]);
    if ids.is_empty() || !ascending {
        return Err(wrong_form);
    }
    Ok(ids)
}

fn meta(object: &Object) -> Result<Option<CanonicalObject>, Error> {
    match object.get("meta") {
        None => Ok(None),
        Some(Value::Object(meta)) if meta.iter().next().is_some() => {
            Ok(Some(CanonicalObject::of(meta)))
        }
        Some(_) => Err(Error::WrongForm {
            member: "meta",
            expected: "a non-empty object",
        }),
    }
}
