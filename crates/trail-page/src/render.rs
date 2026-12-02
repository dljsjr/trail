use std::collections::BTreeMap;

use trail_jcs::Value;

use trail_name::Name;
use trail_payload::{FieldName, RelationType};

use crate::{
    BlockPart, Entry, Error, Frontmatter,
    block::{MARKERS, MIN_MARKER, run},
    scalar,
};

/// What a task's page shows. The caller replaces tokens (storage spec 6.4),
/// writes references as display keys or ids, and writes identities as labels
/// that resolve to them (13.4).
#[derive(Debug, Clone, PartialEq)]
pub struct TaskPage {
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

impl TaskPage {
    pub fn render(&self) -> Result<String, Error> {
        let string = |text: &String| Entry::Value(Value::String(text.clone()));
        let mut entries = vec![
            (fixed("title"), Entry::Value(self.title.clone())),
            (fixed("project"), string(&self.project)),
            (fixed("kind"), string(&self.kind)),
        ];
        if let Some(parent) = &self.parent {
            entries.push((fixed("parent"), string(parent)));
        }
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
        write_page(
            &Frontmatter::new(entries, [])?,
            &self.body,
            &self.conflicts,
            true,
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectPage {
    pub fields: Vec<(FieldName, Value)>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub body: String,
    pub conflicts: Vec<ConflictBlock>,
}

impl ProjectPage {
    pub fn render(&self) -> Result<String, Error> {
        let mut entries: Vec<_> = field_entries(&self.fields).collect();
        entries.extend(times(self.created_at_ms, self.updated_at_ms));
        write_page(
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

fn write_page(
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
    for block in conflicts {
        let ConflictBlock::Field { name, .. } = block;
        let old = items.insert(slot(name.as_str(), task, false), Item::Block(block));
        if matches!(old, Some(Item::Block(_))) {
            return Err(Error::DuplicateKey(name.to_string()));
        }
    }

    let mut page = String::from("---\n");
    for item in items.into_values() {
        match item {
            Item::Entry(key, Entry::Value(value)) => page.push_str(&field_line(key, value)?),
            Item::Entry(key, Entry::List(items)) => {
                page.push_str(&format!("{key}:\n"));
                for item in items {
                    page.push_str(&format!("  - {}\n", scalar::write_string(item)));
                }
            }
            Item::Block(ConflictBlock::Field { name, base, sides }) => {
                let present = |value: &Value| match value {
                    Value::Null => Ok(String::new()),
                    _ => field_line(name.as_str(), value),
                };
                let base = present(base)?;
                let sides = sides.iter().map(present).collect::<Result<Vec<_>, _>>()?;
                let label = BlockPart::Field(name.clone());
                page.push_str(&write_sides(&label, &base, &sides)?);
            }
        }
    }
    page.push_str("---\n");
    if !body.is_empty() {
        page.push_str(&format!("\n{body}\n"));
    }
    Ok(page)
}

fn field_line(key: &str, value: &Value) -> Result<String, Error> {
    let value = scalar::write_value(value).map_err(|source| Error::UnwritableValue {
        key: key.to_owned(),
        source,
    })?;
    Ok(format!("{key}: {value}\n"))
}

fn write_sides(label: &BlockPart, base: &str, sides: &[String]) -> Result<String, Error> {
    let [one, two] = sides else {
        return Err(Error::ConflictSideCount { count: sides.len() });
    };
    let width = sides
        .iter()
        .map(String::as_str)
        .chain([base])
        .flat_map(str::lines)
        .filter_map(|line| {
            let marker = line.chars().next().filter(|c| MARKERS.contains(*c))?;
            Some(run(line, marker) + 1)
        })
        .max()
        .unwrap_or(MIN_MARKER)
        .max(MIN_MARKER);
    let marker = |ch: &str| ch.repeat(width);
    Ok(format!(
        "{} conflict {label}: side 1 of 2\n{one}{} base\n{base}{}\n{two}{} conflict {label}: side 2 of 2\n",
        marker("<"),
        marker("|"),
        marker("="),
        marker(">")
    ))
}
