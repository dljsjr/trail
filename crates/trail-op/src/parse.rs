use std::str::FromStr;

use serde::{Deserialize, de::IgnoredAny};
use serde_json::value::RawValue;
use trail_id::OpId;
use trail_jcs::{Object, Value, parse_canonical};
use trail_name_grammar::TypeName;

use crate::{
    Author, CanonicalObject, EntityType, Error, ImportProvenance, NewerData, OpKind, Operation,
    OperationData, Origin, Record, Source, SpecInt, Subject, Timestamp,
    operation::{ResolvedIds, Revision},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope<P> {
    #[serde(rename = "v")]
    _version: IgnoredAny,
    #[serde(rename = "type")]
    _entity_type: IgnoredAny,
    #[serde(rename = "op")]
    _kind: IgnoredAny,
    #[serde(default, deserialize_with = "trail_jcs::present")]
    entity: Option<String>,
    payload: P,
    lamport: u64,
    #[serde(default, deserialize_with = "trail_jcs::present")]
    nonce: Option<String>,
    ts: u64,
    #[serde(default, deserialize_with = "trail_jcs::present")]
    author: Option<String>,
    source: String,
    #[serde(default, deserialize_with = "trail_jcs::present")]
    resolves: Option<Vec<String>>,
    #[serde(default, deserialize_with = "trail_jcs::present")]
    provenance: Option<Object>,
}

pub(crate) fn record(bytes: &[u8]) -> Result<Record, Error> {
    let Value::Object(object) = parse_canonical(bytes)? else {
        return Err(Error::NotAnObject);
    };
    let (revision, entity_type, kind) = header(&object)?;
    let envelope = object
        .deserialize_as()
        .map_err(|source| with_wire_location(bytes, source))?;
    Ok(Record {
        operation: operation(revision, entity_type, kind, envelope)?,
        bytes: bytes.to_vec(),
        id: OpId::of(bytes),
    })
}

fn with_wire_location(bytes: &[u8], source: serde_json::Error) -> trail_jcs::Error {
    let diagnostic = serde_json::from_slice::<Envelope<Box<RawValue>>>(bytes)
        .err()
        .unwrap_or(source);
    trail_jcs::Error::Decode(diagnostic)
}

fn header(object: &Object) -> Result<(Revision, EntityType, OpKind), Error> {
    let version = match object.get("v").ok_or(Error::MissingMember("v"))? {
        Value::Number(number) => number.as_safe_integer(),
        _ => None,
    }
    .ok_or(Error::WrongForm {
        member: "v",
        expected: SAFE_INTEGER,
    })?;
    if version == 0 {
        return Err(Error::WrongForm {
            member: "v",
            expected: "a whole number from 1 to 2^53 - 1",
        });
    }
    let name = header_string(object, "type")?;
    let entity_type = EntityType::from_name(name);
    if entity_type.is_none() && !TypeName::is_valid(name) {
        return Err(Error::WrongForm {
            member: "type",
            expected: "a type name",
        });
    }
    let op = header_string(object, "op")?;
    let revision = Revision::from_number(version).ok_or(NewerData)?;
    let entity_type = entity_type.ok_or(NewerData)?;
    let kind = OpKind::from_name(op).ok_or(NewerData)?;
    Ok((revision, entity_type, kind))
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
    revision: Revision,
    entity_type: EntityType,
    kind: OpKind,
    envelope: Envelope<Value>,
) -> Result<Operation, Error> {
    let entity = optional(envelope.entity, "entity", AN_ID)?;
    let subject = entity.map_or(Subject::Create, Subject::Change);
    let lamport = positive_integer(envelope.lamport, "lamport")?;
    let nonce = optional(envelope.nonce, "nonce", "a random value of 26 characters")?;
    let author = optional(envelope.author, "author", AN_ID)?;
    let imported = revision == Revision::Import;
    let source = Source::from_name(&envelope.source)
        .filter(|source| (*source == Source::Import) == imported)
        .ok_or(Error::WrongForm {
            member: "source",
            expected: if imported {
                "`import`"
            } else {
                "`command`, `manual_edit`, or `merge`"
            },
        })?;
    if !imported && envelope.provenance.is_some() {
        return Err(Error::ForbiddenMember("provenance"));
    }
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
        Source::Import => Origin::Import {
            nonce: nonce.ok_or(Error::MissingMember("nonce"))?,
            author: author.ok_or(Error::MissingMember("author"))?,
            provenance: provenance(
                &envelope
                    .provenance
                    .ok_or(Error::MissingMember("provenance"))?,
            )?,
        },
    };
    let payload = CanonicalObject::from_member(envelope.payload)?;
    let expected = Revision::required(entity_type, &kind, source, &payload);
    if revision != expected {
        return Err(Error::WrongForm {
            member: "v",
            expected: match expected {
                Revision::Original => "revision 1 for this change",
                Revision::Import => "revision 2 for this import",
                Revision::TaskChanges => "revision 3 for this task change",
            },
        });
    }
    let data = OperationData {
        lamport,
        resolves: resolves(envelope.resolves)?,
        ts: Timestamp::try_from(envelope.ts).map_err(|_| Error::WrongForm {
            member: "ts",
            expected: "milliseconds from the Unix epoch through 9999-12-30T22:00:00.999Z",
        })?,
        payload,
    };
    Operation::with_ordered_resolves(revision, entity_type, kind, subject, origin, data)
}

fn provenance(object: &Object) -> Result<ImportProvenance, Error> {
    if object
        .iter()
        .any(|(name, _)| !matches!(name, "commit" | "path"))
    {
        return Err(Error::WrongForm {
            member: "provenance",
            expected: "an object with only `commit` and `path`",
        });
    }
    let commit = header_string(object, "commit")?
        .parse()
        .map_err(|_| Error::WrongForm {
            member: "provenance.commit",
            expected: "a Git commit ID of 40 lowercase hexadecimal digits",
        })?;
    ImportProvenance::new(commit, header_string(object, "path")?)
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

fn resolves(value: Option<Vec<String>>) -> Result<ResolvedIds, Error> {
    let Some(items) = value else {
        return Ok(ResolvedIds::default());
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
    ResolvedIds::present(ids).ok_or_else(wrong)
}
