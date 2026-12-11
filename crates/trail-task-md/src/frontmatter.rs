//! What the keys and values of a file's frontmatter mean.

use std::collections::{BTreeMap, BTreeSet};

use trail_jcs::Value;
use trail_keys::TaskRef;
use trail_op::EntityType;
use trail_payload::FieldName;
use trail_schema::{Schema, fields};

use crate::{
    Body, Error, FieldLine, ParsedFile, ParsedLocation, ProjectReference, ValueError,
    block::FrontmatterBlock,
};

/// Reads the entries of the frontmatter and the labels of its blocks into a
/// file without a body.
pub(crate) fn read(
    schema: &Schema,
    entries: Vec<trail_yaml::Entry>,
    blocks: Vec<FrontmatterBlock>,
) -> Result<ParsedFile, Error> {
    let mut seen = BTreeSet::new();
    let mut values = BTreeMap::new();
    let mut parent_block = None;
    for block in blocks {
        let (name, block) = match block {
            FrontmatterBlock::Field(name, block) => (name, block),
            FrontmatterBlock::Parent(block) => {
                if parent_block.replace(block).is_some() {
                    return Err(Error::DuplicateKey("parent".to_owned()));
                }
                seen.extend(["project".to_owned(), "parent".to_owned()]);
                continue;
            }
        };
        if !fields::is_known(EntityType::Task, name.as_str()) {
            return Err(Error::UnknownKey(name.as_str().to_owned()));
        }
        if !seen.insert(name.as_str().to_owned()) {
            return Err(Error::DuplicateKey(name.as_str().to_owned()));
        }
        values.insert(name, FieldLine::Block(block));
    }
    let (mut project_line, mut parent_line, mut kind) = (None, None, None);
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
        match key.as_str() {
            "project" => {
                project_line = Some(project(value).map_err(invalid)?);
            }
            "kind" => {
                let word = text(value).map_err(invalid)?;
                kind = Some(
                    schema
                        .parse_task_kind(&word)
                        .map_err(ValueError::from)
                        .map_err(invalid)?,
                );
            }
            "parent" => {
                parent_line = Some(task_value(value).map_err(invalid)?);
            }
            "created_at" => created_at = Some(value),
            "updated_at" => updated_at = Some(value),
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
        location: parent_block.map_or(
            ParsedLocation::Lines {
                project: project_line,
                parent: parent_line,
            },
            ParsedLocation::Block,
        ),
        kind,
        relations,
        fields: values,
        created_at,
        updated_at,
        body: Body::Plain(String::new()),
    })
}

pub(crate) fn project(value: Value) -> Result<ProjectReference, ValueError> {
    ProjectReference::try_from(text(value)?)
}

pub(crate) fn task_value(value: Value) -> Result<TaskRef, ValueError> {
    task(text(value)?)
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
