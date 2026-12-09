use std::{collections::BTreeMap, fmt, str::FromStr};

use trail_id::EntityId;
use trail_jcs::{Value, canonical_string};
use trail_keys::ProjectKey;
use trail_one_line::{OneLine, Title};
use trail_op::EntityType;
use trail_payload::{FieldName, field_name};

use crate::{FieldError, Schema, TaskKind, TaskPriority, TaskResolution, TaskStatus, UNASSIGNED};

pub const TITLE: FieldName = field_name!("title");
pub const STATUS: FieldName = field_name!("status");
pub const PRIORITY: FieldName = field_name!("priority");
pub const RESOLUTION: FieldName = field_name!("resolution");
pub const ASSIGNEE: FieldName = field_name!("assignee");
pub const REPORTER: FieldName = field_name!("reporter");
pub const LEGACY_KEYS: FieldName = field_name!("legacy_keys");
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Title,
    Line,
    ProjectKey,
    AssigneeId,
    ReporterId,
    StringSet,
    TaskStatus,
    TaskPriority,
    TaskResolution,
    ProjectStatus,
}

pub(crate) enum CheckedValue {
    Plain,
    Identity(EntityId),
}

impl Form {
    pub(crate) fn check(self, schema: &Schema, value: &Value) -> Option<CheckedValue> {
        let text = value.as_str();
        let plain = |valid: bool| valid.then_some(CheckedValue::Plain);
        match self {
            Self::Title => plain(text.is_some_and(|text| text.parse::<Title>().is_ok())),
            Self::Line => plain(text.is_some_and(|text| text.parse::<OneLine>().is_ok())),
            Self::ProjectKey => plain(text.is_some_and(|text| text.parse::<ProjectKey>().is_ok())),
            Self::AssigneeId => text?.parse().ok().map(CheckedValue::Identity),
            Self::ReporterId => text?
                .parse()
                .ok()
                .filter(|&id| can_report_task(id))
                .map(CheckedValue::Identity),
            Self::StringSet => plain(stored_strings(value).is_some()),
            Self::TaskStatus => plain(
                text.and_then(|word| schema.stored_task_status(word))
                    .is_some(),
            ),
            Self::TaskPriority => plain(
                text.and_then(|word| schema.stored_task_priority(word))
                    .is_some(),
            ),
            Self::TaskResolution => plain(
                text.and_then(|word| schema.stored_task_resolution(word))
                    .is_some(),
            ),
            Self::ProjectStatus => plain(
                text.and_then(|word| schema.stored_project_status(word))
                    .is_some(),
            ),
        }
    }
}

impl fmt::Display for Form {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Title => "nonempty text on one line",
            Self::Line => "text on one line",
            Self::ProjectKey => "a project key",
            Self::AssigneeId => "an identity ID",
            Self::ReporterId => "an identity ID other than the reserved `UNASSIGNED` identity",
            Self::StringSet => "a nonempty, sorted list of distinct strings",
            Self::TaskStatus => "a task status",
            Self::TaskPriority => "a task priority",
            Self::TaskResolution => "a task resolution",
            Self::ProjectStatus => "a project status",
        })
    }
}

pub fn stored_strings(value: &Value) -> Option<Vec<&str>> {
    let Value::Array(values) = value else {
        return None;
    };
    stored_string_order(
        values
            .iter()
            .map(Value::as_str)
            .collect::<Option<Vec<_>>>()?,
    )
}

/// Keeps the strings if their canonical spellings are nonempty as a set and strictly ordered.
pub fn stored_string_order<T: AsRef<str>>(strings: Vec<T>) -> Option<Vec<T>> {
    let (first, rest) = strings.split_first()?;
    let mut previous = canonical_string(first.as_ref());
    for string in rest {
        let key = canonical_string(string.as_ref());
        if previous >= key {
            return None;
        }
        previous = key;
    }
    Some(strings)
}

pub fn sorted_strings(value: &Value) -> Option<Vec<&str>> {
    let Value::Array(values) = value else {
        return None;
    };
    let mut sorted = BTreeMap::new();
    for value in values {
        let text = value.as_str()?;
        let key = canonical_string(text);
        if sorted.insert(key, text).is_some() {
            return None;
        }
    }
    Some(sorted.into_values().collect())
}

/// Declares stored fields once. The create reader requires every mandatory
/// slot, and later writes use the same field decoders to update typed values.
macro_rules! stored_fields {
    ($fields:ident, $edit:ident, $catalogue:ident;
        required { $( $need:ident: $n_ty:ty => $n_variant:ident($n_name:ident, $n_form:ident, $n_read:expr); )* }
        optional { $( $maybe:ident: $m_ty:ty => $m_variant:ident($m_name:ident, $m_form:ident, $m_read:expr); )* }
    ) => {
        static $catalogue: &[Field] = &[
            $( Field::required($n_name, Form::$n_form), )*
            $( Field::optional($m_name, Form::$m_form), )*
        ];

        #[derive(Clone, Debug)]
        pub struct $fields {
            $( pub $need: $n_ty, )*
            $( pub $maybe: Option<$m_ty>, )*
        }

        pub(crate) enum $edit {
            $( $n_variant($n_ty), )*
            $( $m_variant(Option<$m_ty>), )*
        }

        impl $edit {
            pub(crate) fn read(
                schema: &Schema,
                field: &FieldName,
                value: Option<&Value>,
            ) -> Result<Self, FieldError> {
                $( if field == &$n_name {
                    let value = value.ok_or_else(|| FieldError::Required(field.clone()))?;
                    return read_value(schema, field, Form::$n_form, value, $n_read)
                        .map(Self::$n_variant);
                } )*
                $( if field == &$m_name {
                    let value = value
                        .map(|value| read_value(schema, field, Form::$m_form, value, $m_read))
                        .transpose()?;
                    return Ok(Self::$m_variant(value));
                } )*
                Err(FieldError::Unknown(field.clone()))
            }
        }

        impl $fields {
            pub(crate) fn create(
                edits: impl Iterator<Item = Result<$edit, FieldError>>,
            ) -> Result<Self, FieldError> {
                $( let mut $need = None; )*
                $( let mut $maybe = None; )*
                for edit in edits {
                    match edit? {
                        $( $edit::$n_variant(value) => $need = Some(value), )*
                        $( $edit::$m_variant(value) => $maybe = value, )*
                    }
                }
                Ok(Self {
                    $( $need: $need.ok_or_else(|| FieldError::Missing($n_name))?, )*
                    $( $maybe, )*
                })
            }

            pub(crate) fn apply(&mut self, edit: $edit) {
                match edit {
                    $( $edit::$n_variant(value) => self.$need = value, )*
                    $( $edit::$m_variant(value) => self.$maybe = value, )*
                }
            }
        }
    };
}

fn read_value<T>(
    schema: &Schema,
    field: &FieldName,
    form: Form,
    value: &Value,
    read: impl FnOnce(&Schema, &Value) -> Option<T>,
) -> Result<T, FieldError> {
    read(schema, value).ok_or_else(|| FieldError::WrongForm {
        field: field.clone(),
        expected: form,
    })
}

fn parsed<T: FromStr>(_: &Schema, value: &Value) -> Option<T> {
    value.as_str()?.parse().ok()
}

fn string_set(_: &Schema, value: &Value) -> Option<Vec<String>> {
    Some(
        stored_strings(value)?
            .into_iter()
            .map(str::to_owned)
            .collect(),
    )
}

stored_fields! {
    TaskFields, TaskEdit, TASK;
    required {
        title: Title => Title(TITLE, Title, parsed);
        status: TaskStatus => Status(STATUS, TaskStatus, |schema, value| schema.stored_task_status(value.as_str()?).cloned());
        priority: TaskPriority => Priority(PRIORITY, TaskPriority, |schema, value| schema.stored_task_priority(value.as_str()?).cloned());
        assignee: EntityId => Assignee(ASSIGNEE, AssigneeId, parsed);
        reporter: EntityId => Reporter(REPORTER, ReporterId, |schema, value| parsed(schema, value).filter(|&id| can_report_task(id)));
    }
    optional {
        resolution: TaskResolution => Resolution(RESOLUTION, TaskResolution, |schema, value| schema.stored_task_resolution(value.as_str()?).cloned());
        legacy_keys: Vec<String> => LegacyKeys(LEGACY_KEYS, StringSet, string_set);
    }
}

impl TaskEdit {
    pub(crate) fn identity(&self) -> Option<(FieldName, EntityId)> {
        match self {
            Self::Assignee(id) => Some((ASSIGNEE, *id)),
            Self::Reporter(id) => Some((REPORTER, *id)),
            _ => None,
        }
    }
}

/// A task's checked placement and its current typed fields.
#[derive(Debug, Clone)]
pub struct TaskData {
    pub placement: TaskPlacement,
    pub fields: TaskFields,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskPlacement {
    pub project: EntityId,
    pub kind: TaskKind,
    pub parent: Option<EntityId>,
}
static PROJECT: [Field; 5] = [
    Field::required(KEY, Form::ProjectKey),
    Field::required(NAME, Form::Line),
    Field::optional(DESCRIPTION, Form::Line),
    Field::optional(WHEN_TO_READ, Form::Line),
    Field::optional(STATUS, Form::ProjectStatus),
];
static IDENTITY: [Field; 3] = [
    Field::required(NAME, Form::Line),
    Field::optional(EMAIL, Form::Line),
    Field::optional(ALIASES, Form::StringSet),
];

/// The fields of an entity of `entity_type`, with the form of each.
/// This is a catalogue, not the order to write or show the fields.
pub fn forms(entity_type: EntityType) -> impl Iterator<Item = (&'static FieldName, Form)> {
    for_type(entity_type)
        .iter()
        .map(|field| (&field.name, field.form))
}

pub fn is_known(entity_type: EntityType, name: &str) -> bool {
    find(entity_type, name).is_some()
}

pub fn is_required_on_create(entity_type: EntityType, name: &FieldName) -> bool {
    find(entity_type, name.as_str()).is_some_and(|field| field.required)
}

pub fn is_identity_reference(entity_type: EntityType, name: &FieldName) -> bool {
    find(entity_type, name.as_str())
        .is_some_and(|field| matches!(field.form, Form::AssigneeId | Form::ReporterId))
}

pub fn can_report_task(identity: EntityId) -> bool {
    identity != UNASSIGNED
}

pub(crate) fn find(entity_type: EntityType, name: &str) -> Option<&'static Field> {
    for_type(entity_type)
        .iter()
        .find(|field| field.name.as_str() == name)
}

pub(crate) fn for_type(entity_type: EntityType) -> &'static [Field] {
    match entity_type {
        EntityType::Task => TASK,
        EntityType::Project => &PROJECT,
        EntityType::Identity => &IDENTITY,
    }
}
