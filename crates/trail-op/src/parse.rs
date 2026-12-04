use std::str::FromStr;

use serde::{Deserialize, de::IgnoredAny};
use serde_json::value::RawValue;
use trail_id::OpId;
use trail_jcs::{Object, Value, parse_canonical};
use trail_name_grammar::TypeName;

use crate::{
    CanonicalObject, EntityType, Error, NewerData, OpKind, Operation, Record, Source, Timestamp,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope<'a> {
    #[serde(rename = "v")]
    _version: IgnoredAny,
    #[serde(rename = "type")]
    _entity_type: IgnoredAny,
    #[serde(rename = "op")]
    _kind: IgnoredAny,
    #[serde(default, deserialize_with = "trail_jcs::present")]
    entity: Option<String>,
    #[serde(borrow)]
    payload: &'a RawValue,
    lamport: u64,
    #[serde(default, deserialize_with = "trail_jcs::present")]
    nonce: Option<String>,
    ts: u64,
    #[serde(default, deserialize_with = "trail_jcs::present")]
    author: Option<String>,
    source: String,
    #[serde(default, deserialize_with = "trail_jcs::present")]
    resolves: Option<Vec<String>>,
}

pub(crate) fn record(bytes: &[u8]) -> Result<Record, Error> {
    let Value::Object(object) = parse_canonical(bytes)? else {
        return Err(Error::NotAnObject);
    };
    let (entity_type, kind) = header(&object)?;
    let envelope =
        serde_json::from_slice::<Envelope<'_>>(bytes).map_err(trail_jcs::Error::Decode)?;
    Ok(Record {
        operation: operation(entity_type, kind, envelope)?,
        bytes: bytes.to_vec(),
        id: OpId::of(bytes),
    })
}

fn header(object: &Object) -> Result<(EntityType, OpKind), Error> {
    let version = match object.get("v").ok_or(Error::MissingMember("v"))? {
        Value::Number(number) => number.as_safe_integer(),
        _ => None,
    }
    .ok_or(Error::WrongForm {
        member: "v",
        expected: SAFE_INTEGER,
    })?;
    let version = positive_integer(version, "v")?;
    let name: TypeName = header_string(object, "type")?
        .parse()
        .map_err(|_| Error::WrongForm {
            member: "type",
            expected: "a type name",
        })?;
    let op = header_string(object, "op")?;
    let (1, Some(entity_type), Some(kind)) = (
        version,
        EntityType::from_name(name.as_str()),
        OpKind::from_name(op),
    ) else {
        return Err(NewerData.into());
    };
    Ok((entity_type, kind))
}

fn header_string<'a>(object: &'a Object, member: &'static str) -> Result<&'a str, Error> {
    match object.get(member).ok_or(Error::MissingMember(member))? {
        Value::String(text) => Ok(text),
        _ => Err(Error::WrongForm {
            member,
            expected: "a string",
        }),
    }
}

fn operation(
    entity_type: EntityType,
    kind: OpKind,
    envelope: Envelope<'_>,
) -> Result<Operation, Error> {
    let entity = optional(envelope.entity, "entity", AN_ID)?;
    match (&kind, &entity) {
        (OpKind::Create, Some(_)) => return Err(Error::ForbiddenMember("entity")),
        (OpKind::Create, None) | (_, Some(_)) => {}
        (_, None) => return Err(Error::MissingMember("entity")),
    }
    let lamport = positive_integer(envelope.lamport, "lamport")?;
    let source = Source::from_name(&envelope.source).ok_or(Error::WrongForm {
        member: "source",
        expected: "`command`, `manual_edit`, or `merge`",
    })?;
    let merged = source == Source::Merge;
    let nonce = optional(envelope.nonce, "nonce", "a random value of 26 characters")?;
    let author = optional(envelope.author, "author", AN_ID)?;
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
        resolves: resolves(envelope.resolves)?,
        nonce,
        ts: Timestamp::try_from(envelope.ts).map_err(|_| Error::WrongForm {
            member: "ts",
            expected: "milliseconds from the Unix epoch through 9999-12-30T22:00:00.999Z",
        })?,
        author,
        source,
        payload: CanonicalObject::from_member(envelope.payload)?,
    })
}

const AN_ID: &str = "an ID";
pub(crate) const SAFE_INTEGER: &str = "a whole number from 0 to 2^53 - 1";

fn integer(value: u64, member: &'static str) -> Result<u64, Error> {
    trail_jcs::Number::from_safe_integer(value)
        .map(|_| value)
        .ok_or(Error::WrongForm {
            member,
            expected: SAFE_INTEGER,
        })
}

fn positive_integer(value: u64, member: &'static str) -> Result<u64, Error> {
    match integer(value, member)? {
        0 => Err(Error::WrongForm {
            member,
            expected: "a whole number from 1 to 2^53 - 1",
        }),
        n => Ok(n),
    }
}

fn optional<T: FromStr>(
    value: Option<String>,
    member: &'static str,
    expected: &'static str,
) -> Result<Option<T>, Error> {
    value
        .map(|text| {
            text.parse()
                .map_err(|_| Error::WrongForm { member, expected })
        })
        .transpose()
}

fn resolves(value: Option<Vec<String>>) -> Result<Vec<OpId>, Error> {
    let Some(items) = value else {
        return Ok(Vec::new());
    };
    let wrong = || Error::WrongForm {
        member: "resolves",
        expected: "an array of IDs",
    };
    let ids: Vec<OpId> = items
        .iter()
        .map(|text| text.parse())
        .collect::<Result<_, _>>()
        .map_err(|_| wrong())?;
    if ids.is_empty() || !ids.windows(2).all(|pair| pair[0] < pair[1]) {
        return Err(wrong());
    }
    Ok(ids)
}
