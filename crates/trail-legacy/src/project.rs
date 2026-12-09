use jiff::Timestamp;
use trail_keys::ProjectKey;
use trail_one_line::OneLine;
use trail_op::ImportPath;
use trail_schema::{ProjectStatus, Schema};
use trail_task::Body;

use crate::{DataError, Family, task::sections};

#[derive(Debug, PartialEq, Eq)]
pub struct Project {
    pub key: ProjectKey,
    pub path: ImportPath,
    pub metadata: Option<ProjectMetadata>,
    pub(crate) families: Vec<Family>,
}

impl Project {
    pub fn families(&self) -> &[Family] {
        &self.families
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct ProjectMetadata {
    pub name: OneLine,
    pub description: OneLine,
    pub when_to_read: OneLine,
    pub status: ProjectStatus,
    pub created_at: Timestamp,
    pub body: Body,
}

pub(crate) fn parse(
    schema: &Schema,
    bytes: &[u8],
    key: &ProjectKey,
) -> Result<ProjectMetadata, DataError> {
    let text = std::str::from_utf8(bytes)?.replace("\r\n", "\n");
    let (yaml, markdown) = sections(&text)?;
    let mut name = None;
    let mut description = None;
    let mut when_to_read = None;
    let mut status = None;
    let mut created_at = None;
    let mut file_key = None;
    for entry in trail_yaml::read_mapping(yaml)? {
        match entry.key.as_str() {
            "key" => file_key = Some(required_text(&entry.value, "key")?.to_owned()),
            "name" => name = Some(line(&entry.value, "name")?),
            "description" => description = Some(line(&entry.value, "description")?),
            "when_to_read" => when_to_read = Some(line(&entry.value, "when_to_read")?),
            "status" => {
                status = schema
                    .stored_project_status(required_text(&entry.value, "status")?)
                    .cloned()
            }
            "created_at" => {
                created_at = Some(
                    required_text(&entry.value, "created_at")?
                        .parse()
                        .map_err(|_| DataError::Field("created_at"))?,
                );
            }
            _ => return Err(DataError::UnknownField(entry.key)),
        }
    }
    if file_key.as_deref() != Some(key.as_str()) {
        return Err(DataError::Field("key"));
    }
    Ok(ProjectMetadata {
        name: name.ok_or(DataError::Field("name"))?,
        description: description.ok_or(DataError::Field("description"))?,
        when_to_read: when_to_read.ok_or(DataError::Field("when_to_read"))?,
        status: status.ok_or(DataError::Field("status"))?,
        created_at: created_at.ok_or(DataError::Field("created_at"))?,
        body: markdown.parse().map_err(|_| DataError::Field("body"))?,
    })
}

fn required_text<'a>(
    value: &'a trail_jcs::Value,
    field: &'static str,
) -> Result<&'a str, DataError> {
    value.as_str().ok_or(DataError::Field(field))
}

fn line(value: &trail_jcs::Value, field: &'static str) -> Result<OneLine, DataError> {
    required_text(value, field)?
        .parse()
        .map_err(|_| DataError::Field(field))
}
