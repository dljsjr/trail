use trail_jcs::Value;

use trail_name::Name;
use trail_payload::{FieldName, RelationType};

use crate::{Entry, Error, Frontmatter, scalar};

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
        entries.extend(sorted_fields(&self.fields));
        entries.extend(times(self.created_at_ms, self.updated_at_ms));
        let mut relations: Vec<_> = self
            .relations
            .iter()
            .filter(|(_, peers)| !peers.is_empty())
            .map(|(key, peers)| {
                let mut peers = peers.clone();
                peers.sort();
                (key.as_ref().clone(), Entry::List(peers))
            })
            .collect();
        relations.sort_by(|(a, _), (b, _)| a.cmp(b));
        entries.extend(relations);
        write_page(&Frontmatter::new(entries, [])?, &self.body)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectPage {
    pub fields: Vec<(FieldName, Value)>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub body: String,
}

impl ProjectPage {
    pub fn render(&self) -> Result<String, Error> {
        let mut entries = sorted_fields(&self.fields);
        entries.extend(times(self.created_at_ms, self.updated_at_ms));
        write_page(&Frontmatter::new(entries, [])?, &self.body)
    }
}

fn fixed(name: &str) -> Name {
    name.parse().expect("a fixed key is a valid name")
}

fn sorted_fields(fields: &[(FieldName, Value)]) -> Vec<(Name, Entry)> {
    let mut fields: Vec<_> = fields
        .iter()
        .map(|(key, value)| (key.as_ref().clone(), Entry::Value(value.clone())))
        .collect();
    fields.sort_by(|(a, _), (b, _)| a.cmp(b));
    fields
}

fn times(created_at_ms: u64, updated_at_ms: u64) -> [(Name, Entry); 2] {
    let time = |ms| Entry::Value(Value::String(trail_timestamp::utc(ms)));
    [
        (fixed("created_at"), time(created_at_ms)),
        (fixed("updated_at"), time(updated_at_ms)),
    ]
}

fn write_page(frontmatter: &Frontmatter, body: &str) -> Result<String, Error> {
    let mut page = String::from("---\n");
    for (key, entry) in frontmatter.iter() {
        match entry {
            Entry::Value(value) => {
                let text = scalar::write_value(value).map_err(|source| Error::UnwritableValue {
                    key: key.to_string(),
                    source,
                })?;
                page.push_str(&format!("{key}: {text}\n"));
            }
            Entry::List(items) => {
                page.push_str(&format!("{key}:\n"));
                for item in items {
                    page.push_str(&format!("  - {}\n", scalar::write_string(item)));
                }
            }
        }
    }
    page.push_str("---\n");
    if !body.is_empty() {
        page.push_str(&format!("\n{body}\n"));
    }
    Ok(page)
}
