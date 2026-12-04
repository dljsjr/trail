use std::str::FromStr;

use trail_id::OpId;
use trail_jcs::{Object, Value, parse_canonical};

use trail_name_grammar::TypeName;

use crate::{EntityType, Error, NewerData, OpKind, Operation, Record, Source};

const KNOWN_MEMBERS: &[&str] = &[
    "v", "type", "entity", "op", "payload", "lamport", "nonce", "ts", "author", "source",
    "resolves",
];

pub(crate) fn record(bytes: &[u8]) -> Result<Record, Error> {
    let Value::Object(object) = parse_canonical(bytes)? else {
        return Err(Error::NotAnObject);
    };
    Ok(Record {
        operation: operation(&object)?,
        bytes: bytes.to_vec(),
        id: OpId::of(bytes),
    })
}

fn operation(object: &Object) -> Result<Operation, Error> {
    let version = positive_integer(object, "v")?;
    let name: TypeName = string(object, "type")?
        .parse()
        .map_err(|_| Error::WrongForm {
            member: "type",
            expected: "a type name",
        })?;
    let op = string(object, "op")?;
    let (1, Some(entity_type), Some(kind)) = (
        version,
        EntityType::from_name(name.as_str()),
        OpKind::from_name(op),
    ) else {
        return Err(NewerData.into());
    };
    if let Some((name, _)) = object
        .iter()
        .find(|(name, _)| !KNOWN_MEMBERS.contains(name))
    {
        return Err(Error::UnknownMember(name.to_owned()));
    }
    let entity = optional(object, "entity", AN_ID)?;
    match (&kind, &entity) {
        (OpKind::Create, Some(_)) => return Err(Error::ForbiddenMember("entity")),
        (OpKind::Create, None) | (_, Some(_)) => {}
        (_, None) => return Err(Error::MissingMember("entity")),
    }
    let lamport = positive_integer(object, "lamport")?;
    let source = Source::from_name(string(object, "source")?).ok_or(Error::WrongForm {
        member: "source",
        expected: "`command`, `manual_edit`, or `merge`",
    })?;
    let merged = source == Source::Merge;
    let nonce = optional(object, "nonce", "a random value of 26 characters")?;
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
    Ok(Operation {
        entity_type,
        kind,
        entity,
        lamport,
        resolves: resolves(object)?,
        nonce,
        ts: integer(object, "ts")?,
        author,
        source,
        payload: match required(object, "payload")? {
            Value::Object(payload) => payload.try_into()?,
            _ => {
                return Err(Error::WrongForm {
                    member: "payload",
                    expected: "an object",
                });
            }
        },
    })
}

const AN_ID: &str = "an ID";
pub(crate) const SAFE_INTEGER: &str = "a whole number from 0 to 2^53 - 1";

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

fn positive_integer(object: &Object, member: &'static str) -> Result<u64, Error> {
    match integer(object, member)? {
        0 => Err(Error::WrongForm {
            member,
            expected: "a whole number from 1 to 2^53 - 1",
        }),
        n => Ok(n),
    }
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
        expected: "an array of IDs",
    };
    let Value::Array(items) = value else {
        return Err(wrong_form);
    };
    let ids: Vec<OpId> = items
        .iter()
        .map(|item| text_as(item, "resolves", "an array of IDs"))
        .collect::<Result<_, _>>()?;
    let ascending = ids.windows(2).all(|pair| pair[0] < pair[1]);
    if ids.is_empty() || !ascending {
        return Err(wrong_form);
    }
    Ok(ids)
}
