//! What the keys and values of a file's frontmatter mean (spec 13.3, 13.4,
//! 13.7).

use std::collections::{BTreeMap, BTreeSet};

use trail_jcs::Value;
use trail_op::EntityType;
use trail_payload::{FieldName, RelationType};
use trail_schema::{Schema, fields};

use crate::{
    BlockPart, Error, ParsedBlock, ParsedFile, ParsedKind, Placement, ProjectReference,
    TaskReference, ValueError, model::Slot,
};

/// The type of the file being read, and what its keys may be.
#[derive(Clone, Copy)]
pub(crate) enum FileType<'a> {
    Task(&'a Schema),
    Project,
}

impl<'a> FileType<'a> {
    pub fn entity_type(self) -> EntityType {
        match self {
            Self::Task(_) => EntityType::Task,
            Self::Project => EntityType::Project,
        }
    }

    fn relation(self, key: &str) -> Option<&'a RelationType> {
        match self {
            Self::Task(schema) => schema
                .relation_types()
                .iter()
                .find(|relation| relation.as_str() == key),
            Self::Project => None,
        }
    }
}

/// Reads the entries of the frontmatter and the labels of its blocks into a
/// file without a body.
pub(crate) fn read(
    file_type: FileType<'_>,
    entries: Vec<trail_yaml::Entry>,
    blocks: Vec<ParsedBlock>,
) -> Result<ParsedFile, Error> {
    let mut seen = BTreeSet::new();
    for block in &blocks {
        let BlockPart::Field(name) = &block.part else {
            continue;
        };
        if !fields::is_known(file_type.entity_type(), name.as_str()) {
            return Err(Error::UnknownKey(name.as_str().to_owned()));
        }
        if !seen.insert(name.as_str().to_owned()) {
            return Err(Error::DuplicateKey(name.as_str().to_owned()));
        }
    }
    let mut placement = Placement::default();
    let mut relations = BTreeMap::new();
    let mut values = BTreeMap::new();
    let [mut created_at, mut updated_at] = [None, None];
    for trail_yaml::Entry { line, key, value } in entries {
        if !seen.insert(key.clone()) {
            return Err(Error::DuplicateKey(key));
        }
        let relation = file_type.relation(&key);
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
        match (file_type, Slot::of(&key, file_type.entity_type())) {
            (FileType::Task(_), Slot::Project) => {
                placement.project = Some(project(value).map_err(invalid)?);
            }
            (FileType::Task(schema), Slot::Kind) => {
                let word = text(value).map_err(invalid)?;
                let kind = schema.parse_task_kind(&word).map_err(ValueError::from);
                placement.kind = Some(kind.map_err(invalid)?);
            }
            (FileType::Task(_), Slot::Parent) => {
                placement.parent = Some(task(value).map_err(invalid)?);
            }
            (_, Slot::Created) => created_at = Some(value),
            (_, Slot::Updated) => updated_at = Some(value),
            _ => {
                let Ok(name) = key.parse::<FieldName>() else {
                    return Err(Error::InvalidKey(key));
                };
                if !fields::is_known(file_type.entity_type(), &key) {
                    return Err(Error::UnknownKey(key));
                }
                values.insert(name, value);
            }
        }
    }
    Ok(ParsedFile {
        kind: match file_type {
            FileType::Task(_) => ParsedKind::Task {
                placement,
                relations,
            },
            FileType::Project => ParsedKind::Project,
        },
        fields: values,
        created_at,
        updated_at,
        body: String::new(),
        blocks,
    })
}

fn text(value: Value) -> Result<String, ValueError> {
    match value {
        Value::String(text) => Ok(text),
        _ => Err(ValueError::NotText),
    }
}

fn task(value: Value) -> Result<TaskReference, ValueError> {
    let reference = text(value)?;
    if let Ok(id) = reference.parse() {
        return Ok(TaskReference::Id(id));
    }
    match reference.parse() {
        Ok(key) => Ok(TaskReference::Key(key)),
        Err(source) => Err(ValueError::TaskReference { reference, source }),
    }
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

fn references(value: Value) -> Result<Vec<TaskReference>, ValueError> {
    let Value::Array(items) = value else {
        return Err(ValueError::NotAList);
    };
    items
        .into_iter()
        .map(|item| match item {
            Value::String(_) => task(item),
            _ => Err(ValueError::NotAList),
        })
        .collect()
}
