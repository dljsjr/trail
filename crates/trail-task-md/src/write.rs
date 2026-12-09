use std::collections::BTreeMap;

use trail_jcs::Value;
use trail_log::Sides;
use trail_op::Timestamp;
use trail_payload::{FieldName, RelationType};

use crate::{
    Error,
    block::{BlockPart, MARKERS, MIN_MARKER, run},
    model::Slot,
    scalar,
};

/// What a task file shows. The caller writes references as display keys or ids,
/// and identities as labels that resolve to them.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskFile {
    pub project: String,
    pub kind: String,
    pub parent: Option<String>,
    pub fields: Vec<(FieldName, Value)>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// The peers of each relation type are written in the order given.
    /// `TaskView` gives the same order for the same state, so that the same
    /// state always writes the same bytes.
    pub relations: Vec<(RelationType, Vec<String>)>,
    pub body: String,
    pub conflicts: Vec<ConflictBlock>,
    /// Generated descriptions of active rules, not editable frontmatter values.
    pub rule_notes: Vec<String>,
}

pub struct Markdown {
    pub text: String,
    pub body_width: Option<usize>,
}

impl TaskFile {
    pub fn write(&self) -> Result<String, Error> {
        Ok(self.render()?.text)
    }

    pub fn render(&self) -> Result<Markdown, Error> {
        let mut lines: Vec<_> = field_lines(&self.fields).collect();
        lines.extend(
            placement_fields(&self.project, &self.kind, self.parent.as_deref()).map(
                |(key, text)| {
                    let value = Written::Value(Value::String(text.to_owned()));
                    (Slot::of(key), key, value)
                },
            ),
        );
        lines.extend(times(self.created_at, self.updated_at));
        lines.extend(
            self.relations
                .iter()
                .filter(|(_, peers)| !peers.is_empty())
                .map(|(relation, peers)| {
                    let key = relation.as_str();
                    (Slot::Relation(key), key, Written::List(peers.clone()))
                }),
        );
        write_file(lines, &self.body, &self.conflicts, &self.rule_notes)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConflictBlock {
    Field {
        name: FieldName,
        base: Option<Value>,
        sides: Sides<Option<Value>>,
    },
    Body {
        base: String,
        sides: Sides<String>,
    },
}

fn placement_fields<'a>(
    project: &'a str,
    kind: &'a str,
    parent: Option<&'a str>,
) -> impl Iterator<Item = (&'static str, &'a str)> {
    [("project", project), ("kind", kind)]
        .into_iter()
        .chain(parent.map(|value| ("parent", value)))
}

/// What stands after a key.
enum Written {
    Value(Value),
    List(Vec<String>),
}

type Keyed<'a> = (Slot<'a>, &'a str, Written);

fn field_lines(fields: &[(FieldName, Value)]) -> impl Iterator<Item = Keyed<'_>> {
    fields.iter().map(|(name, value)| {
        let key = name.as_str();
        (Slot::of(key), key, Written::Value(value.clone()))
    })
}

fn times<'a>(created_at: Timestamp, updated_at: Timestamp) -> [Keyed<'a>; 2] {
    [("created_at", created_at), ("updated_at", updated_at)].map(|(key, instant)| {
        let value = Written::Value(Value::String(instant.to_string()));
        (Slot::of(key), key, value)
    })
}

enum Item<'a> {
    Line(&'a str, Written),
    Block(&'a ConflictBlock),
}

fn write_file(
    lines: Vec<Keyed<'_>>,
    body: &str,
    conflicts: &[ConflictBlock],
    rule_notes: &[String],
) -> Result<Markdown, Error> {
    let mut items = BTreeMap::new();
    for (slot, key, value) in lines {
        if items.insert(slot, Item::Line(key, value)).is_some() {
            return Err(Error::DuplicateKey(key.to_owned()));
        }
    }
    let mut body_block = None;
    for block in conflicts {
        let key = match block {
            ConflictBlock::Field { name, .. } => name.as_str(),
            ConflictBlock::Body { .. } => {
                if body_block.replace(block).is_some() {
                    return Err(Error::DuplicateKey("body".to_owned()));
                }
                continue;
            }
        };
        let old = items.insert(Slot::of(key), Item::Block(block));
        if matches!(old, Some(Item::Block(_))) {
            return Err(Error::DuplicateKey(key.to_owned()));
        }
    }

    let mut text = String::from("---\n");
    for item in items.into_values() {
        match item {
            Item::Line(key, Written::Value(value)) => text.push_str(&field_line(key, &value)?),
            Item::Line(key, Written::List(items)) => {
                text.push_str(&format!("{key}:\n"));
                for item in items {
                    let item = scalar::write_string(&item).map_err(unwritable(key))?;
                    text.push_str(&format!("  - {item}\n"));
                }
            }
            Item::Block(block) => text.push_str(&write_block(block)?.0),
        }
    }
    if !rule_notes.is_empty() {
        text.push_str("# Rule conflicts (generated):\n");
        for line in rule_notes
            .iter()
            .flat_map(|note| note.split_terminator(['\r', '\n']))
            .filter(|line| !line.is_empty())
        {
            text.push_str("# ");
            text.push_str(line);
            text.push('\n');
        }
    }
    text.push_str("---\n");
    let (body, body_width) = if let Some(block) = body_block {
        let (text, width) = write_block(block)?;
        (text, Some(width))
    } else {
        (body_lines(body), None)
    };
    if !body.is_empty() {
        text.push('\n');
        text.push_str(&body);
    }
    Ok(Markdown { text, body_width })
}

fn write_block(block: &ConflictBlock) -> Result<(String, usize), Error> {
    match block {
        ConflictBlock::Field { name, base, sides } => {
            let present = |value: &Option<Value>| match value {
                None => Ok(String::new()),
                Some(value) => field_line(name.as_str(), value),
            };
            let base = present(base)?;
            let sides = Sides {
                first: present(&sides.first)?,
                second: present(&sides.second)?,
                rest: sides.rest.iter().map(present).collect::<Result<_, _>>()?,
            };
            Ok(write_sides(&BlockPart::Field(name.clone()), &base, &sides))
        }
        ConflictBlock::Body { base, sides } => {
            let sides = sides.map_ref(|text| body_lines(text));
            Ok(write_sides(&BlockPart::Body, &body_lines(base), &sides))
        }
    }
}

fn body_lines(body: &str) -> String {
    if body.is_empty() {
        String::new()
    } else {
        format!("{body}\n")
    }
}

fn field_line(key: &str, value: &Value) -> Result<String, Error> {
    let value = scalar::write_value(value).map_err(unwritable(key))?;
    Ok(format!("{key}: {value}\n"))
}

fn unwritable(key: &str) -> impl FnOnce(trail_jcs::Error) -> Error + '_ {
    move |source| Error::UnwritableValue {
        key: key.to_owned(),
        source,
    }
}

fn write_sides(label: &BlockPart, base: &str, sides: &Sides<String>) -> (String, usize) {
    let width = marker_width(sides.iter().map(String::as_str).chain([base]));
    let marker = |ch: &str| ch.repeat(width);
    if sides.rest.is_empty() {
        let Sides {
            first: one,
            second: two,
            ..
        } = sides;
        return (
            format!(
                "{} conflict {label}: side 1 of 2\n{one}{} base\n{base}{}\n{two}{} conflict {label}: side 2 of 2\n",
                marker("<"),
                marker("|"),
                marker("="),
                marker(">")
            ),
            width,
        );
    }
    let mut text = format!("{} conflict {label}\n", marker("<"));
    let plus = marker("+");
    let count = sides.rest.len() + 2;
    for (index, side) in sides.iter().enumerate() {
        text.push_str(&format!("{plus} side {} of {count}\n{side}", index + 1));
        if index == 0 {
            text.push_str(&format!("{} base\n{base}", marker("-")));
        }
    }
    text.push_str(&format!("{} conflict {label} ends\n", marker(">")));
    (text, width)
}

fn marker_width<'a>(values: impl IntoIterator<Item = &'a str>) -> usize {
    values
        .into_iter()
        .flat_map(str::lines)
        .filter_map(|line| {
            let marker = line.chars().next().filter(|c| MARKERS.contains(*c))?;
            Some(run(line, marker) + 1)
        })
        .fold(MIN_MARKER, usize::max)
}
