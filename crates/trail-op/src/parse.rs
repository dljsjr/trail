use std::{collections::BTreeSet, str::FromStr};

use serde::{Deserialize, de::IgnoredAny};
use serde_json::value::RawValue;
use trail_id::OpId;
use trail_jcs::{Object, Value, parse_canonical};
use trail_name_grammar::TypeName;

use crate::{
    Author, CanonicalObject, EntityType, Error, NewerData, OpKind, Operation, OperationData,
    Origin, Record, Source, SpecInt, Subject, Timestamp,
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
        version.get(),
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
    let subject = entity.map_or(Subject::Create, Subject::Change);
    let lamport = positive_integer(envelope.lamport, "lamport")?;
    let source = Source::from_name(&envelope.source).ok_or(Error::WrongForm {
        member: "source",
        expected: "`command`, `manual_edit`, or `merge`",
    })?;
    let nonce = optional(envelope.nonce, "nonce", "a random value of 26 characters")?;
    let author = optional(envelope.author, "author", AN_ID)?;
    let origin = match source {
        Source::Merge => {
            if nonce.is_some() {
                return Err(Error::ForbiddenMember("nonce"));
            }
            if author.is_some() {
                return Err(Error::ForbiddenMember("author"));
            }
            Origin::Merge
        }
        Source::Command | Source::ManualEdit => {
            let nonce = nonce.ok_or(Error::MissingMember("nonce"))?;
            let author = author.map_or(Author::ThisIdentity, Author::Identity);
            if source == Source::Command {
                Origin::Command { nonce, author }
            } else {
                Origin::ManualEdit { nonce, author }
            }
        }
    };
    let data = OperationData {
        lamport,
        resolves: resolves(envelope.resolves)?,
        ts: Timestamp::try_from(envelope.ts).map_err(|_| Error::WrongForm {
            member: "ts",
            expected: "milliseconds from the Unix epoch through 9999-12-30T22:00:00.999Z",
        })?,
        payload: CanonicalObject::from_member(envelope.payload)?,
    };
    Operation::new(entity_type, kind, subject, origin, data)
}

const AN_ID: &str = "an ID";
const SAFE_INTEGER: &str = "a whole number from 0 to 2^53 - 1";

fn positive_integer(value: u64, member: &'static str) -> Result<SpecInt, Error> {
    SpecInt::try_from(value).map_err(|_| Error::WrongForm {
        member,
        expected: if value == 0 {
            "a whole number from 1 to 2^53 - 1"
        } else {
            SAFE_INTEGER
        },
    })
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

fn resolves(value: Option<Vec<String>>) -> Result<BTreeSet<OpId>, Error> {
    let Some(items) = value else {
        return Ok(BTreeSet::new());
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
    Ok(ids.into_iter().collect())
}
