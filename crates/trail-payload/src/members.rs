use std::str::FromStr;

use trail_jcs::{Object, Value};

use crate::Error;
pub(crate) fn only(object: &Object, known: &[&str]) -> Result<(), Error> {
    if let Some((name, _)) = object.iter().find(|(name, _)| !known.contains(name)) {
        return Err(Error::UnknownMember(name.to_owned()));
    }
    Ok(())
}

pub(crate) fn required<'a>(object: &'a Object, member: &'static str) -> Result<&'a Value, Error> {
    object.get(member).ok_or(Error::MissingMember(member))
}

pub(crate) fn string<'a>(object: &'a Object, member: &'static str) -> Result<&'a str, Error> {
    match required(object, member)? {
        Value::String(text) => Ok(text),
        _ => Err(Error::WrongForm {
            member,
            expected: "a string",
        }),
    }
}

pub(crate) fn parsed<T: FromStr>(
    object: &Object,
    member: &'static str,
    expected: &'static str,
) -> Result<T, Error> {
    match required(object, member)? {
        Value::String(text) => text.parse().ok(),
        _ => None,
    }
    .ok_or(Error::WrongForm { member, expected })
}

pub(crate) fn nullable<T: FromStr>(
    object: &Object,
    member: &'static str,
    expected: &'static str,
) -> Result<Option<T>, Error> {
    match required(object, member)? {
        Value::Null => Ok(None),
        _ => parsed(object, member, expected).map(Some),
    }
}

pub(crate) fn object<'a>(object: &'a Object, member: &'static str) -> Result<&'a Object, Error> {
    object_value(required(object, member)?, member)
}

pub(crate) fn object_value<'a>(
    value: &'a Value,
    member: &'static str,
) -> Result<&'a Object, Error> {
    match value {
        Value::Object(object) => Ok(object),
        _ => Err(Error::WrongForm {
            member,
            expected: "an object",
        }),
    }
}

/// An array of strings that parse as `T`, in strictly ascending order: a set
/// (storage spec 3.1, rule 3). It may be empty.
pub(crate) fn set<T: FromStr + Ord>(
    object: &Object,
    member: &'static str,
    expected: &'static str,
) -> Result<Vec<T>, Error> {
    let wrong = Error::WrongForm { member, expected };
    let Value::Array(items) = required(object, member)? else {
        return Err(wrong);
    };
    let members: Vec<T> = items
        .iter()
        .map(|item| match item {
            Value::String(text) => text.parse().ok(),
            _ => None,
        })
        .collect::<Option<_>>()
        .ok_or(Error::WrongForm { member, expected })?;
    if members.windows(2).all(|pair| pair[0] < pair[1]) {
        Ok(members)
    } else {
        Err(wrong)
    }
}
