use std::collections::BTreeSet;

use trail_id::EntityId;
use trail_jcs::Value;
use trail_keys::ProjectKey;
use trail_one_line::OneLine;
use trail_op::EntityType;
use trail_payload::{FieldName, field_name};

use crate::Title;

pub const TITLE: FieldName = field_name!("title");
pub const STATUS: FieldName = field_name!("status");
pub const PRIORITY: FieldName = field_name!("priority");
pub const RESOLUTION: FieldName = field_name!("resolution");
pub const ASSIGNEE: FieldName = field_name!("assignee");
pub const REPORTER: FieldName = field_name!("reporter");
pub const LEGACY_KEY: FieldName = field_name!("legacy_key");
pub const KEY: FieldName = field_name!("key");
pub const NAME: FieldName = field_name!("name");
pub const DESCRIPTION: FieldName = field_name!("description");
pub const WHEN_TO_READ: FieldName = field_name!("when_to_read");
pub const EMAIL: FieldName = field_name!("email");
pub const ALIASES: FieldName = field_name!("aliases");

pub(crate) struct Field {
    pub name: FieldName,
    pub required: bool,
    pub form: Form,
}

impl Field {
    const fn required(name: FieldName, form: Form) -> Self {
        Self {
            name,
            required: true,
            form,
        }
    }

    const fn optional(name: FieldName, form: Form) -> Self {
        Self {
            name,
            required: false,
            form,
        }
    }
}

pub(crate) enum Form {
    Title,
    Text,
    Line,
    ProjectKey,
    IdentityId,
    Aliases,
}

impl Form {
    pub fn check(&self, value: &Value) -> Result<(), &'static str> {
        if value == &Value::Null {
            return Ok(());
        }
        let text = match value {
            Value::String(text) => Some(text.as_str()),
            _ => None,
        };
        let (valid, expected) = match self {
            Self::Title => (
                text.is_some_and(|text| text.parse::<Title>().is_ok()),
                "nonempty text on one line",
            ),
            Self::Text => (text.is_some(), "text"),
            Self::Line => (
                text.is_some_and(|text| text.parse::<OneLine>().is_ok()),
                "text on one line",
            ),
            Self::ProjectKey => (
                text.is_some_and(|text| text.parse::<ProjectKey>().is_ok()),
                "a project key",
            ),
            Self::IdentityId => (
                text.is_some_and(|text| text.parse::<EntityId>().is_ok()),
                "an identity ID",
            ),
            Self::Aliases => (distinct_strings(value), "a list of distinct strings"),
        };
        valid.then_some(()).ok_or(expected)
    }
}

fn distinct_strings(value: &Value) -> bool {
    let Value::Array(values) = value else {
        return false;
    };
    let mut seen = BTreeSet::new();
    values.iter().all(|value| match value {
        Value::String(text) => seen.insert(text),
        _ => false,
    })
}

static TASK: [Field; 7] = [
    Field::required(TITLE, Form::Title),
    Field::required(STATUS, Form::Text),
    Field::required(PRIORITY, Form::Text),
    Field::optional(RESOLUTION, Form::Text),
    Field::optional(ASSIGNEE, Form::IdentityId),
    Field::required(REPORTER, Form::IdentityId),
    Field::optional(LEGACY_KEY, Form::Text),
];
static PROJECT: [Field; 5] = [
    Field::required(KEY, Form::ProjectKey),
    Field::required(NAME, Form::Line),
    Field::optional(DESCRIPTION, Form::Line),
    Field::optional(WHEN_TO_READ, Form::Line),
    Field::optional(STATUS, Form::Text),
];
static IDENTITY: [Field; 3] = [
    Field::required(NAME, Form::Line),
    Field::optional(EMAIL, Form::Line),
    Field::optional(ALIASES, Form::Aliases),
];

pub fn is_known(entity_type: EntityType, name: &str) -> bool {
    find(entity_type, name).is_some()
}

pub(crate) fn find(entity_type: EntityType, name: &str) -> Option<&'static Field> {
    for_type(entity_type)
        .iter()
        .find(|field| field.name.as_str() == name)
}

pub(crate) fn for_type(entity_type: EntityType) -> &'static [Field] {
    match entity_type {
        EntityType::Task => &TASK,
        EntityType::Project => &PROJECT,
        EntityType::Identity => &IDENTITY,
    }
}
