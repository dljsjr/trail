use trail_jcs::{Object, Value};
use trail_op::CanonicalObject;

use crate::{Create, FieldName, Placement};

pub fn encode_create(create: Create) -> Result<CanonicalObject, trail_op::Error> {
    let fields = Object::new(
        create
            .fields
            .into_iter()
            .map(|(field, value)| (field.as_str().to_owned(), value)),
    )
    .expect("field names in a map are unique");
    let mut members = vec![("fields", Value::Object(fields))];
    if !create.body.is_empty() {
        members.push(("body", Value::String(create.body)));
    }
    if let Some(placement) = create.placement {
        members.push(("placement", placement.into()));
    }
    encode_object(object(members))
}

pub fn encode_set_field(
    field: FieldName,
    value: Value,
) -> Result<CanonicalObject, trail_op::Error> {
    encode_object(object([
        ("field", Value::String(field.as_str().into())),
        ("value", value),
    ]))
}

pub fn encode_set_body(body: String) -> Result<CanonicalObject, trail_op::Error> {
    encode_object(object([("body", Value::String(body))]))
}

impl From<Placement> for Value {
    fn from(placement: Placement) -> Self {
        let parent = placement
            .parent
            .map_or(Value::Null, |id| Value::String(id.to_string()));
        Value::Object(object([
            ("kind", Value::String(placement.kind)),
            ("parent", parent),
            ("project", Value::String(placement.project.to_string())),
        ]))
    }
}

fn object<'a>(members: impl IntoIterator<Item = (&'a str, Value)>) -> Object {
    Object::new(
        members
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value)),
    )
    .expect("payload object keys are unique")
}

fn encode_object(value: Object) -> Result<CanonicalObject, trail_op::Error> {
    CanonicalObject::try_from(&value)
}
