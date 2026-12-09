//! What the keys and values of a file's frontmatter mean.

use std::collections::{BTreeMap, BTreeSet};

use trail_jcs::Value;
use trail_keys::TaskRef;
use trail_op::EntityType;
use trail_payload::FieldName;
use trail_schema::{Schema, fields};

use crate::{
    Body, Error, FieldLine, ParsedFile, Placement, ProjectReference, ValueError, block::FieldBlock,
    model::Slot,
};

/// Reads the entries of the frontmatter and the labels of its blocks into a
/// file without a body.
pub(crate) fn read(
    schema: &Schema,
    entries: Vec<trail_yaml::Entry>,
    blocks: Vec<FieldBlock>,
) -> Result<ParsedFile, Error> {
    let mut seen = BTreeSet::new();
    let mut values = BTreeMap::new();
    for (name, block) in blocks {
        if !fields::is_known(EntityType::Task, name.as_str()) {
            return Err(Error::UnknownKey(name.as_str().to_owned()));
        }
        if !seen.insert(name.as_str().to_owned()) {
            return Err(Error::DuplicateKey(name.as_str().to_owned()));
        }
        values.insert(name, FieldLine::Block(block));
    }
    let mut placement = Placement::default();
    let mut relations = BTreeMap::new();
    let [mut created_at, mut updated_at] = [None, None];
    for trail_yaml::Entry { line, key, value } in entries {
        if !seen.insert(key.clone()) {
            return Err(Error::DuplicateKey(key));
        }
        let relation = schema
            .relation_types()
            .iter()
            .find(|relation| relation.as_str() == key);
        if value == Value::Null {
            return Err(Error::NoValue {
                line,
                key,
                list: relation.is_some(),
            });
        }
        let invalid = |source| Error::InvalidValue {
            line,
            key: key.clone(),
            source,
        };
        if let Some(relation) = relation {
            relations.insert(relation.clone(), references(value).map_err(invalid)?);
            continue;
        }
        match Slot::of(&key) {
            Slot::Project => {
                placement.project = Some(project(value).map_err(invalid)?);
            }
            Slot::Kind => {
                let word = text(value).map_err(invalid)?;
                let kind = schema.parse_task_kind(&word).map_err(ValueError::from);
                placement.kind = Some(kind.map_err(invalid)?);
            }
            Slot::Parent => {
                placement.parent = Some(task(text(value).map_err(invalid)?).map_err(invalid)?);
            }
            Slot::Created => created_at = Some(value),
            Slot::Updated => updated_at = Some(value),
            _ => {
                let Ok(name) = key.parse::<FieldName>() else {
                    return Err(Error::InvalidKey(key));
                };
                if !fields::is_known(EntityType::Task, &key) {
                    return Err(Error::UnknownKey(key));
                }
                values.insert(name, FieldLine::Plain(value));
            }
        }
    }
    Ok(ParsedFile {
        placement,
        relations,
        fields: values,
        created_at,
        updated_at,
        body: Body::Plain(String::new()),
    })
}

fn text(value: Value) -> Result<String, ValueError> {
    match value {
        Value::String(text) => Ok(text),
        _ => Err(ValueError::NotText),
    }
}

fn task(reference: String) -> Result<TaskRef, ValueError> {
    reference
        .parse()
        .map_err(|source| ValueError::TaskReference { reference, source })
}

fn project(value: Value) -> Result<ProjectReference, ValueError> {
    let reference = text(value)?;
    if let Ok(id) = reference.parse() {
        return Ok(ProjectReference::Id(id));
    }
    match reference.parse() {
        Ok(key) => Ok(ProjectReference::Key(key)),
        Err(_) => Err(ValueError::ProjectReference(reference)),
    }
}

fn references(value: Value) -> Result<Vec<TaskRef>, ValueError> {
    let Value::Array(items) = value else {
        return Err(ValueError::NotAList);
    };
    items
        .into_iter()
        .map(|item| match item {
            Value::String(reference) => task(reference),
            _ => Err(ValueError::NotAList),
        })
        .collect()
}
