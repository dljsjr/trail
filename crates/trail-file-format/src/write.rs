use std::collections::BTreeMap;

use trail_jcs::Value;
use trail_name_grammar::Name;
use trail_payload::{FieldName, RelationType};

use crate::{
    BlockPart, Entry, Error, FilePlacement, Frontmatter, NoteLabel,
    block::{MARKERS, MIN_MARKER, run},
    scalar,
};

/// What a task file shows. The caller replaces tokens (storage spec 6.4),
/// writes references as display keys or ids, and writes identities as labels
/// that resolve to them (13.4).
#[derive(Debug, Clone, PartialEq)]
pub struct TaskFile {
    pub title: Value,
    pub project: String,
    pub kind: String,
    pub parent: Option<String>,
    pub fields: Vec<(FieldName, Value)>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub relations: Vec<(RelationType, Vec<String>)>,
    pub body: String,
    pub conflicts: Vec<ConflictBlock>,
}

impl TaskFile {
    pub fn write(&self) -> Result<String, Error> {
        let mut entries = vec![(fixed("title"), Entry::Value(self.title.clone()))];
        entries.extend(
            placement_fields(&self.project, &self.kind, self.parent.as_deref())
                .map(|(key, text)| (fixed(key), Entry::Value(Value::String(text.to_owned())))),
        );
        entries.extend(field_entries(&self.fields));
        entries.extend(times(self.created_at_ms, self.updated_at_ms));
        entries.extend(
            self.relations
                .iter()
                .filter(|(_, peers)| !peers.is_empty())
                .map(|(key, peers)| {
                    let mut peers = peers.clone();
                    peers.sort();
                    (key.as_ref().clone(), Entry::List(peers))
                }),
        );
        write_file(
            &Frontmatter::new(entries, [])?,
            &self.body,
            &self.conflicts,
            true,
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectFile {
    pub fields: Vec<(FieldName, Value)>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub body: String,
    pub conflicts: Vec<ConflictBlock>,
}

impl ProjectFile {
    pub fn write(&self) -> Result<String, Error> {
        let mut entries: Vec<_> = field_entries(&self.fields).collect();
        entries.extend(times(self.created_at_ms, self.updated_at_ms));
        write_file(
            &Frontmatter::new(entries, [])?,
            &self.body,
            &self.conflicts,
            false,
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConflictBlock {
    Field {
        name: FieldName,
        base: Value,
        sides: Vec<Value>,
    },
    Placement {
        base: FilePlacement,
        sides: Vec<FilePlacement>,
    },
    Body {
        base: String,
        sides: Vec<String>,
    },
    Note {
        label: NoteLabel,
        text: String,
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

fn fixed(name: &str) -> Name {
    name.parse().expect("a fixed key is a valid name")
}

fn field_entries(fields: &[(FieldName, Value)]) -> impl Iterator<Item = (Name, Entry)> {
    fields
        .iter()
        .map(|(key, value)| (key.as_ref().clone(), Entry::Value(value.clone())))
}

fn times(created_at_ms: u64, updated_at_ms: u64) -> [(Name, Entry); 2] {
    let time = |ms| Entry::Value(Value::String(trail_timestamp::utc(ms)));
    [
        (fixed("created_at"), time(created_at_ms)),
        (fixed("updated_at"), time(updated_at_ms)),
    ]
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Slot<'a> {
    Title,
    Project,
    Kind,
    Parent,
    Field(&'a str),
    Created,
    Updated,
    Note(&'a NoteLabel),
    Relation(&'a str),
}

fn slot(key: &str, task: bool, relation: bool) -> Slot<'_> {
    if relation {
        return Slot::Relation(key);
    }
    match (task, key) {
        (true, "title") => Slot::Title,
        (true, "project") => Slot::Project,
        (true, "kind") => Slot::Kind,
        (true, "parent") => Slot::Parent,
        (_, "created_at") => Slot::Created,
        (_, "updated_at") => Slot::Updated,
        _ => Slot::Field(key),
    }
}

enum Item<'a> {
    Entry(&'a str, &'a Entry),
    Block(&'a ConflictBlock),
}

fn write_file(
    frontmatter: &Frontmatter,
    body: &str,
    conflicts: &[ConflictBlock],
    task: bool,
) -> Result<String, Error> {
    let mut items: BTreeMap<_, _> = frontmatter
        .iter()
        .map(|(key, entry)| {
            let key = key.as_str();
            (
                slot(key, task, matches!(entry, Entry::List(_))),
                Item::Entry(key, entry),
            )
        })
        .collect();
    let mut body_block = None;
    for block in conflicts {
        let key = match block {
            ConflictBlock::Field { name, .. } => name.as_str(),
            ConflictBlock::Placement { .. } => {
                items.remove(&Slot::Kind);
                items.remove(&Slot::Parent);
                "project"
            }
            ConflictBlock::Body { .. } => {
                if body_block.replace(block).is_some() {
                    return Err(Error::DuplicateKey("body".to_owned()));
                }
                continue;
            }
            ConflictBlock::Note { label, .. } => {
                items.insert(Slot::Note(label), Item::Block(block));
                continue;
            }
        };
        let old = items.insert(slot(key, task, false), Item::Block(block));
        if matches!(old, Some(Item::Block(_))) {
            return Err(Error::DuplicateKey(key.to_owned()));
        }
    }

    let mut text = String::from("---\n");
    for item in items.into_values() {
        match item {
            Item::Entry(key, Entry::Value(value)) => text.push_str(&field_line(key, value)?),
            Item::Entry(key, Entry::List(items)) => {
                text.push_str(&format!("{key}:\n"));
                for item in items {
                    text.push_str(&format!("  - {}\n", scalar::write_string(item)));
                }
            }
            Item::Block(block) => text.push_str(&write_block(block)?),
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
            let present = |value: &Value| match value {
                Value::Null => Ok(String::new()),
                _ => field_line(name.as_str(), value),
            };
            let base = present(base)?;
            let sides = sides.iter().map(present).collect::<Result<Vec<_>, _>>()?;
            write_sides(&BlockPart::Field(name.clone()), &base, &sides)
        }
        ConflictBlock::Placement { base, sides } => {
            let lines = |placement: &FilePlacement| {
                placement_fields(
                    &placement.project,
                    &placement.kind,
                    placement.parent.as_deref(),
                )
                .map(|(key, value)| format!("{key}: {}\n", scalar::write_string(value)))
                .collect::<String>()
            };
            let sides: Vec<_> = sides.iter().map(lines).collect();
            write_sides(&BlockPart::Placement, &lines(base), &sides)
        }
        ConflictBlock::Body { base, sides } => {
            let sides: Vec<_> = sides.iter().map(|text| body_lines(text)).collect();
            write_sides(&BlockPart::Body, &body_lines(base), &sides)
        }
        ConflictBlock::Note { label, text } => {
            let width = marker_width([text.as_str()]);
            Ok(format!(
                "{} conflict {label}\n{}{} conflict {label} ends\n",
                "<".repeat(width),
                body_lines(text),
                ">".repeat(width),
            ))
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
    let value = scalar::write_value(value).map_err(|source| Error::UnwritableValue {
        key: key.to_owned(),
        source,
    })?;
    Ok(format!("{key}: {value}\n"))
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
