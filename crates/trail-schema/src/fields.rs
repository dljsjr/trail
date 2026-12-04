use trail_op::EntityType;
use trail_payload::{FieldName, field_name};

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
}

impl Field {
    const fn required(name: FieldName) -> Self {
        Self {
            name,
            required: true,
        }
    }

    const fn optional(name: FieldName) -> Self {
        Self {
            name,
            required: false,
        }
    }
}

static TASK: [Field; 7] = [
    Field::required(TITLE),
    Field::required(STATUS),
    Field::required(PRIORITY),
    Field::optional(RESOLUTION),
    Field::optional(ASSIGNEE),
    Field::required(REPORTER),
    Field::optional(LEGACY_KEY),
];
static PROJECT: [Field; 5] = [
    Field::required(KEY),
    Field::required(NAME),
    Field::optional(DESCRIPTION),
    Field::optional(WHEN_TO_READ),
    Field::optional(STATUS),
];
static IDENTITY: [Field; 3] = [
    Field::required(NAME),
    Field::optional(EMAIL),
    Field::optional(ALIASES),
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
