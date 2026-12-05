use std::collections::BTreeMap;

use trail_jcs::Value;
use trail_op::{EntityType, Timestamp};
use trail_payload::{FieldName, RelationType};

use crate::{
    BlockPart, Error,
    block::{MARKERS, MIN_MARKER, run},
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

impl TaskFile {
    pub fn write(&self) -> Result<String, Error> {
        let ty = EntityType::Task;
        let mut lines: Vec<_> = field_lines(&self.fields, ty).collect();
        lines.extend(
            placement_fields(&self.project, &self.kind, self.parent.as_deref()).map(
                |(key, text)| {
                    let value = Written::Value(Value::String(text.to_owned()));
                    (Slot::of(key, ty), key, value)
                },
            ),
        );
        lines.extend(times(self.created_at, self.updated_at, ty));
        lines.extend(
            self.relations
                .iter()
                .filter(|(_, peers)| !peers.is_empty())
                .map(|(relation, peers)| {
                    let key = relation.as_str();
                    (Slot::Relation(key), key, Written::List(peers.clone()))
                }),
        );
        write_file(lines, &self.body, &self.conflicts, &self.rule_notes, ty)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectFile {
    pub fields: Vec<(FieldName, Value)>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub body: String,
    pub conflicts: Vec<ConflictBlock>,
}

impl ProjectFile {
    pub fn write(&self) -> Result<String, Error> {
        let ty = EntityType::Project;
        let mut lines: Vec<_> = field_lines(&self.fields, ty).collect();
        lines.extend(times(self.created_at, self.updated_at, ty));
        write_file(lines, &self.body, &self.conflicts, &[], ty)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConflictBlock {
    Field {
        name: FieldName,
        base: Option<Value>,
        sides: Vec<Option<Value>>,
    },
    Body {
        base: String,
        sides: Vec<String>,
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

fn field_lines(fields: &[(FieldName, Value)], ty: EntityType) -> impl Iterator<Item = Keyed<'_>> {
    fields.iter().map(move |(name, value)| {
        let key = name.as_str();
        (Slot::of(key, ty), key, Written::Value(value.clone()))
    })
}

fn times<'a>(created_at: Timestamp, updated_at: Timestamp, ty: EntityType) -> [Keyed<'a>; 2] {
    [("created_at", created_at), ("updated_at", updated_at)].map(|(key, instant)| {
        let value = Written::Value(Value::String(instant.to_string()));
        (Slot::of(key, ty), key, value)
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
    ty: EntityType,
) -> Result<String, Error> {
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
        let old = items.insert(Slot::of(key, ty), Item::Block(block));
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
            Item::Block(block) => text.push_str(&write_block(block)?),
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
    let body = body_block.map_or_else(|| Ok(body_lines(body)), write_block)?;
    if !body.is_empty() {
        text.push('\n');
        text.push_str(&body);
    }
    Ok(text)
}

fn write_block(block: &ConflictBlock) -> Result<String, Error> {
    match block {
        ConflictBlock::Field { name, base, sides } => {
            let present = |value: &Option<Value>| match value {
                None => Ok(String::new()),
                Some(value) => field_line(name.as_str(), value),
            };
            let base = present(base)?;
            let sides = sides.iter().map(present).collect::<Result<Vec<_>, _>>()?;
            write_sides(&BlockPart::Field(name.clone()), &base, &sides)
        }
        ConflictBlock::Body { base, sides } => {
            let sides: Vec<_> = sides.iter().map(|text| body_lines(text)).collect();
            write_sides(&BlockPart::Body, &body_lines(base), &sides)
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

fn unwritable(key: &str) -> impl FnOnce(trail_jcs::Error) -> Error {
    let key = key.to_owned();
    |source| Error::UnwritableValue { key, source }
}

fn write_sides(label: &BlockPart, base: &str, sides: &[String]) -> Result<String, Error> {
    let width = marker_width(sides.iter().map(String::as_str).chain([base]));
    let marker = |ch: &str| ch.repeat(width);
    match sides {
        [] | [_] => Err(Error::ConflictSideCount { count: sides.len() }),
        [one, two] => Ok(format!(
            "{} conflict {label}: side 1 of 2\n{one}{} base\n{base}{}\n{two}{} conflict {label}: side 2 of 2\n",
            marker("<"),
            marker("|"),
            marker("="),
            marker(">")
        )),
        _ => {
            let mut text = format!("{} conflict {label}\n", marker("<"));
            let plus = marker("+");
            let count = sides.len();
            for (index, side) in sides.iter().enumerate() {
                text.push_str(&format!("{plus} side {} of {count}\n{side}", index + 1));
                if index == 0 {
                    text.push_str(&format!("{} base\n{base}", marker("-")));
                }
            }
            text.push_str(&format!("{} conflict {label} ends\n", marker(">")));
            Ok(text)
        }
    }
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
