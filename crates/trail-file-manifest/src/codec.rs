use std::collections::BTreeMap;

use trail_held_reason::Diagnostic;
use trail_jcs::{Number, Object, Value, canonicalize, parse_canonical};
use trail_layout::Tips;
use trail_object_id::ObjectId;

use crate::{DecodeError, FileBase, FileEntry, Held, Manifest, PinState, Pinned, WriteIntent};

const MAGIC: &str = "trail-render-record";
const FORMAT: u64 = 3;

impl Manifest {
    pub fn encode(&self) -> Vec<u8> {
        let files = Value::Array(self.files.iter().map(file).collect());
        let intent = self.intent.as_ref().map_or(Value::Null, intent);
        let tips = tips(&self.tips);
        let (format, object) = if self.pinned.is_empty() {
            (
                1,
                object([("files", files), ("intent", intent), ("tips", tips)]),
            )
        } else {
            let pinned = Value::Array(self.pinned.iter().map(pinned).collect());
            (
                FORMAT,
                object([
                    ("files", files),
                    ("intent", intent),
                    ("pinned", pinned),
                    ("tips", tips),
                ]),
            )
        };
        let mut bytes = format!("{MAGIC} {format}\n").into_bytes();
        bytes.extend(canonicalize(&object).expect("a record is not nested deeply"));
        bytes.push(b'\n');
        bytes
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let (header, body) = split_header(bytes)?;
        let version = header
            .strip_prefix(MAGIC)
            .and_then(|rest| rest.strip_prefix(' '))
            .and_then(|version| version.parse::<u64>().ok())
            .ok_or(DecodeError::NoHeader)?;
        if version > FORMAT {
            return Err(DecodeError::NewerVersion(version));
        }
        let body = body.strip_suffix(b"\n").unwrap_or(body);
        let Value::Object(record) = parse_canonical(body).map_err(DecodeError::NotCanonical)?
        else {
            return Err(DecodeError::Member("record"));
        };
        let record = Value::Object(record);
        let (record_members, pinned) = match version {
            1 => (
                members(&record, "record", ["files", "intent", "tips"])?,
                BTreeMap::new(),
            ),
            2 | FORMAT => {
                let root = members(&record, "record", ["files", "intent", "pinned", "tips"])?;
                (root, read_pinned(root, version)?)
            }
            _ => return Err(DecodeError::NoHeader),
        };
        Ok(Manifest {
            tips: read_tips(member(record_members, "tips")?)?,
            intent: match member(record_members, "intent")? {
                Value::Null => None,
                value => Some(read_intent(value)?),
            },
            files: read_files(member(record_members, "files")?)?,
            pinned,
        })
    }
}

fn split_header(bytes: &[u8]) -> Result<(&str, &[u8]), DecodeError> {
    let end = bytes
        .iter()
        .position(|&byte| byte == b'\n')
        .ok_or(DecodeError::NoHeader)?;
    let header = std::str::from_utf8(&bytes[..end]).map_err(|_| DecodeError::NoHeader)?;
    Ok((header, &bytes[end + 1..]))
}

fn object<const N: usize>(members: [(&str, Value); N]) -> Value {
    let members = members.map(|(name, value)| (name.to_owned(), value));
    Value::Object(Object::new(members).expect("member names are distinct"))
}

fn text(value: impl ToString) -> Value {
    Value::String(value.to_string())
}

fn tip_text(value: Option<ObjectId>) -> Value {
    value.map_or(Value::Null, text)
}

fn tips(tips: &Tips) -> Value {
    object([
        ("identities", tip_text(tips.identities)),
        ("projects", tip_text(tips.projects)),
        ("tasks", tip_text(tips.tasks)),
    ])
}

fn intent(intent: &WriteIntent) -> Value {
    let files = intent
        .files
        .iter()
        .map(|(path, hash)| object([("hash", text(hash)), ("path", text(path))]))
        .collect();
    object([("files", Value::Array(files)), ("tips", tips(&intent.tips))])
}

fn file((path, entry): (&String, &FileEntry)) -> Value {
    object([
        ("entity", text(entry.entity)),
        ("hash", text(entry.hash)),
        ("mtime_ns", text(entry.mtime_ns)),
        ("path", text(path)),
        ("racy", Value::Bool(entry.racy)),
        (
            "size",
            Value::Number(
                Number::from_safe_integer(entry.size).expect("a file size is below 2^53"),
            ),
        ),
    ])
}

fn pinned((path, file): (&String, &Pinned)) -> Value {
    let held = match &file.state {
        PinState::Held(held) => object([
            ("hash", text(held.hash)),
            ("reason", diagnostic(&held.reason)),
        ]),
        PinState::PendingCheck => Value::Null,
    };
    object([
        (
            "base",
            file.base.as_ref().map_or(Value::Null, |base| {
                object([
                    ("rendered", tips(&base.written)),
                    (
                        "intended",
                        base.interrupted.as_ref().map_or(Value::Null, tips),
                    ),
                ])
            }),
        ),
        ("entity", text(file.entity)),
        ("held", held),
        ("path", text(path)),
    ])
}

fn diagnostic(reason: &Diagnostic) -> Value {
    object([
        ("kind", text(reason.kind.as_str())),
        (
            "messages",
            Value::Array(reason.messages().map(text).collect()),
        ),
    ])
}

fn read_diagnostic(value: &Value) -> Result<Diagnostic, DecodeError> {
    let reason = members(value, "reason", ["kind", "messages"])?;
    let kind = parsed(reason, "kind")?;
    let [head, causes @ ..] = array(reason, "messages")? else {
        return Err(DecodeError::Member("messages"));
    };
    let message = |value: &Value| match value {
        Value::String(text) => Ok(text.clone()),
        _ => Err(DecodeError::Member("messages")),
    };
    Ok(Diagnostic::new(
        kind,
        message(head)?,
        causes.iter().map(message).collect::<Result<_, _>>()?,
    ))
}

fn read_pinned(root: &Object, version: u64) -> Result<BTreeMap<String, Pinned>, DecodeError> {
    let mut pinned = BTreeMap::new();
    for value in array(root, "pinned")? {
        let item = members(value, "pinned", ["base", "entity", "held", "path"])?;
        let base = match member(item, "base")? {
            Value::Null => None,
            value => {
                let bases = members(value, "base", ["rendered", "intended"])?;
                Some(FileBase {
                    written: read_tips(member(bases, "rendered")?)?,
                    interrupted: match member(bases, "intended")? {
                        Value::Null => None,
                        interrupted => Some(read_tips(interrupted)?),
                    },
                })
            }
        };
        let state = match member(item, "held")? {
            Value::Null => PinState::PendingCheck,
            value => {
                let held = members(value, "held", ["hash", "reason"])?;
                let hash = parsed(held, "hash")?;
                if version == 2 {
                    string(held, "reason")?;
                    PinState::PendingCheck
                } else {
                    PinState::Held(Held {
                        hash,
                        reason: read_diagnostic(member(held, "reason")?)?,
                    })
                }
            }
        };
        if pinned
            .insert(
                string(item, "path")?.to_owned(),
                Pinned {
                    entity: parsed(item, "entity")?,
                    base,
                    state,
                },
            )
            .is_some()
        {
            return Err(DecodeError::Member("pinned"));
        }
    }
    Ok(pinned)
}

/// The object that `value` is, if it has exactly the members `names`.
fn members<'a, const N: usize>(
    value: &'a Value,
    what: &'static str,
    names: [&'static str; N],
) -> Result<&'a Object, DecodeError> {
    let Value::Object(object) = value else {
        return Err(DecodeError::Member(what));
    };
    for name in names {
        member(object, name)?;
    }
    if object.iter().count() != N {
        return Err(DecodeError::Member(what));
    }
    Ok(object)
}

fn member<'a>(object: &'a Object, name: &'static str) -> Result<&'a Value, DecodeError> {
    object.get(name).ok_or(DecodeError::Member(name))
}

fn string<'a>(object: &'a Object, name: &'static str) -> Result<&'a str, DecodeError> {
    match member(object, name)? {
        Value::String(text) => Ok(text),
        _ => Err(DecodeError::Member(name)),
    }
}

fn parsed<T: std::str::FromStr>(object: &Object, name: &'static str) -> Result<T, DecodeError> {
    string(object, name)?
        .parse()
        .map_err(|_| DecodeError::Member(name))
}

fn optional_tip(object: &Object, name: &'static str) -> Result<Option<ObjectId>, DecodeError> {
    match member(object, name)? {
        Value::Null => Ok(None),
        Value::String(text) => text
            .parse()
            .map(Some)
            .map_err(|_| DecodeError::Member(name)),
        _ => Err(DecodeError::Member(name)),
    }
}

fn read_tips(value: &Value) -> Result<Tips, DecodeError> {
    let tips = members(value, "tips", ["identities", "projects", "tasks"])?;
    Ok(Tips {
        identities: optional_tip(tips, "identities")?,
        projects: optional_tip(tips, "projects")?,
        tasks: optional_tip(tips, "tasks")?,
    })
}

fn array<'a>(object: &'a Object, name: &'static str) -> Result<&'a [Value], DecodeError> {
    match member(object, name)? {
        Value::Array(items) => Ok(items),
        _ => Err(DecodeError::Member(name)),
    }
}

fn read_intent(value: &Value) -> Result<WriteIntent, DecodeError> {
    let intent = members(value, "intent", ["files", "tips"])?;
    let mut files = BTreeMap::new();
    for item in array(intent, "files")? {
        let file = members(item, "files", ["hash", "path"])?;
        let path = string(file, "path")?.to_owned();
        if files.insert(path, parsed(file, "hash")?).is_some() {
            return Err(DecodeError::Member("files"));
        }
    }
    Ok(WriteIntent {
        tips: read_tips(member(intent, "tips")?)?,
        files,
    })
}

fn read_files(items: &Value) -> Result<BTreeMap<String, FileEntry>, DecodeError> {
    let Value::Array(items) = items else {
        return Err(DecodeError::Member("files"));
    };
    let mut files = BTreeMap::new();
    for item in items {
        let file = members(
            item,
            "files",
            ["entity", "hash", "mtime_ns", "path", "racy", "size"],
        )?;
        let entry = FileEntry {
            entity: parsed(file, "entity")?,
            hash: parsed(file, "hash")?,
            size: match member(file, "size")? {
                Value::Number(number) => number
                    .as_safe_integer()
                    .ok_or(DecodeError::Member("size"))?,
                _ => return Err(DecodeError::Member("size")),
            },
            mtime_ns: parsed(file, "mtime_ns")?,
            racy: match member(file, "racy")? {
                Value::Bool(racy) => *racy,
                _ => return Err(DecodeError::Member("racy")),
            },
        };
        if files
            .insert(string(file, "path")?.to_owned(), entry)
            .is_some()
        {
            return Err(DecodeError::Member("files"));
        }
    }
    Ok(files)
}
