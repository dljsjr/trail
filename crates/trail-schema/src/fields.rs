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

static TASK: [FieldName; 7] = [
    TITLE, STATUS, PRIORITY, RESOLUTION, ASSIGNEE, REPORTER, LEGACY_KEY,
];
static PROJECT: [FieldName; 5] = [KEY, NAME, DESCRIPTION, WHEN_TO_READ, STATUS];
static IDENTITY: [FieldName; 3] = [NAME, EMAIL, ALIASES];

pub(crate) fn for_type(entity_type: EntityType) -> &'static [FieldName] {
    match entity_type {
        EntityType::Task => &TASK,
        EntityType::Project => &PROJECT,
        EntityType::Identity => &IDENTITY,
    }
}
